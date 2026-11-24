//! TCK-st5d: the cross-project change feed, `GET /api/events` — one frame
//! per changed project, whoever wrote, and one watcher for as long as
//! anyone listens.

use super::*;

/// How long to wait for something that must happen (never a silence window):
/// ticks are a second apart, and a loaded machine stretches them.
const LONG: Duration = Duration::from_secs(60);

/// The cross-project feed, past its `hello`.
fn connect(server: &Server) -> SseClient {
    let mut client = SseClient::connect_path(server.port, "/api/events", &[]);
    assert_eq!(client.status, 200);
    let hello = client.next_frame(LONG).expect("hello");
    assert_eq!(hello.event.as_deref(), Some("hello"));
    client
}

/// The next event frame (heartbeats skipped).
fn next_event(client: &mut SseClient) -> Value {
    let deadline = Instant::now() + LONG;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let Some(frame) = client.next_frame(left) else {
            break;
        };
        if let Some(event) = &frame.event {
            let data = frame.data_json();
            assert_eq!(frame.id, None, "no id, nothing to resume: {data}");
            assert_eq!(data["type"], json!(event), "{data}");
            return data;
        }
    }
    panic!("no event within {LONG:?}");
}

fn changed(code: &str) -> Value {
    json!({"type": "project", "project": code, "kind": "changed"})
}

fn registry_changed() -> Value {
    json!({"type": "projects", "kind": "changed"})
}

/// Frames up to and including `last`, none of which may be in `never`.
/// Others may come first: one command is several commits and a tick may
/// fall between them, and a project slow to answer its first probe is
/// announced when it does.
fn until(client: &mut SseClient, last: &Value, never: &[Value]) {
    loop {
        let frame = next_event(client);
        if frame == *last {
            return;
        }
        assert!(!never.contains(&frame), "unexpected {frame}");
    }
}

/// `count` heartbeats in a row with no event between them.
fn heartbeats(client: &mut SseClient, count: usize) -> Result<(), Value> {
    for _ in 0..count {
        let frame = client.next_frame(LONG).expect("a heartbeat");
        if frame.event.is_some() {
            return Err(frame.data_json());
        }
    }
    Ok(())
}

/// Read until the feed has been quiet for `count` heartbeats.
fn settle_feed(client: &mut SseClient, count: usize) {
    let deadline = Instant::now() + LONG;
    while heartbeats(client, count).is_err() {
        assert!(Instant::now() < deadline, "the feed never settled");
    }
}

/// Two projects and a fast heartbeat.
fn beating() -> (Server, PathBuf) {
    let server = Server::spawn(
        ServeOpts::new("TCK")
            .project("ALP", "second")
            .env("TICKET_SSE_HEARTBEAT_MS", "250"),
    );
    let alp = server.extra_roots[0].clone();
    (server, alp)
}

fn pair() -> (Server, PathBuf) {
    let server = Server::spawn(ServeOpts::new("TCK").project("ALP", "second"));
    let alp = server.extra_roots[0].clone();
    (server, alp)
}

fn new_ticket_in(server: &Server, root: &Path) {
    server
        .world
        .cli(root)
        .run(["task", "new", "From the CLI"])
        .ok();
}

/// Retry `check` until it holds.
fn wait_for(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !check() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Whether no other connection, in any process, has the database of `root`
/// open: leaving WAL mode takes an exclusive lock, which any open
/// connection denies.
fn nobody_has_open(root: &Path) -> bool {
    let conn = rusqlite::Connection::open(root.join(".ticket/ticket.db")).expect("open");
    conn.busy_timeout(Duration::ZERO).expect("timeout");
    let mode = |mode: &str| -> rusqlite::Result<String> {
        conn.query_row(&format!("PRAGMA journal_mode={mode}"), (), |row| row.get(0))
    };
    let alone = matches!(mode("DELETE"), Ok(now) if now == "delete");
    if alone {
        // A watcher may be opening it right now.
        wait_for("back to WAL", || mode("WAL").is_ok());
    }
    alone
}

#[test]
fn hello_carries_the_fallback_contract() {
    let (server, _) = pair();
    let mut client = SseClient::connect_path(server.port, "/api/events", &[]);
    assert_eq!(client.status, 200);
    assert_eq!(client.header("content-type"), "text/event-stream");
    assert_eq!(client.header("cache-control"), "no-cache");
    let hello = client.next_frame(LONG).expect("hello");
    assert_eq!(hello.event.as_deref(), Some("hello"));
    assert_eq!(hello.id, None);
    assert_eq!(
        hello.data_json(),
        json!({"type": "hello", "fallback": {"poll_ms": 10000}})
    );
}

/// API and CLI writes, in the boot project and in another one, each
/// announce their own project and no other; and the feed wakes no project
/// hub (a hub allocates the `event` counter).
#[test]
fn writes_in_either_project_announce_it() {
    let (server, alp) = beating();
    let mut client = connect(&server);
    let post = |code: &str| {
        api(
            &server,
            "POST",
            &format!("/api/projects/{code}/tasks"),
            json!({"title": "From the API"}),
        );
    };
    for (code, other) in [("TCK", "ALP"), ("ALP", "TCK")] {
        let root = if code == "TCK" { &server.root } else { &alp };
        settle_feed(&mut client, 8);
        post(code);
        until(&mut client, &changed(code), &[changed(other)]);
        settle_feed(&mut client, 8);
        new_ticket_in(&server, root);
        until(&mut client, &changed(code), &[changed(other)]);
    }

    for root in [&server.root, &alp] {
        let hubs: i64 = rusqlite::Connection::open(root.join(".ticket/ticket.db"))
            .expect("open")
            .query_row(
                "SELECT COUNT(*) FROM counters WHERE name = 'event'",
                (),
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(hubs, 0, "a project hub was created");
    }
}

/// Registering and unregistering a project: `projects`, and a project that
/// joins is watched from then on.
#[test]
fn registry_changes_are_announced_and_followed() {
    let (server, _) = pair();
    let mut client = connect(&server);
    let gam = server.world.dir("third");
    server.world.cli(&gam).run(["init", "GAM"]).ok();
    until(&mut client, &registry_changed(), &[changed("GAM")]);
    // Its first look is a change: it may have written before that.
    until(&mut client, &changed("GAM"), &[]);
    new_ticket_in(&server, &gam);
    until(&mut client, &changed("GAM"), &[]);

    server
        .world
        .cli(server.world.root())
        .run(["project", "unregister", "GAM"])
        .ok();
    until(&mut client, &registry_changed(), &[]);
    wait_for("the dropped project is let go", || nobody_has_open(&gam));
    // Nobody reports it any more.
    new_ticket_in(&server, &gam);
    new_ticket_in(&server, &server.root);
    until(&mut client, &changed("TCK"), &[changed("GAM")]);
}

/// A database that goes away and comes back is two changes; nothing is
/// created where it was.
#[test]
fn a_database_that_comes_and_goes_is_announced() {
    let (server, alp) = pair();
    let mut client = connect(&server);
    let away = server.world.root().join("away");
    std::fs::rename(alp.join(".ticket"), &away).expect("take it away");
    until(&mut client, &changed("ALP"), &[]);
    assert!(!alp.join(".ticket").exists());
    std::fs::rename(&away, alp.join(".ticket")).expect("bring it back");
    until(&mut client, &changed("ALP"), &[]);
    new_ticket_in(&server, &alp);
    until(&mut client, &changed("ALP"), &[]);
}

/// One watcher: it opens a project no request ever touched with the first
/// subscriber, keeps it through the second one's, and lets go after the
/// last; a later subscriber gets a new one.
#[test]
fn the_watcher_stops_with_the_last_subscriber() {
    let server = Server::spawn(
        ServeOpts::new("TCK")
            .project("ALP", "second")
            .env("TICKET_SSE_HEARTBEAT_MS", "200"),
    );
    let alp = server.extra_roots[0].clone();
    assert!(nobody_has_open(&alp), "no subscriber, no watcher");
    for _ in 0..3 {
        let mut first = connect(&server);
        let second = connect(&server);
        wait_for("the watcher opened it", || !nobody_has_open(&alp));
        drop(second);
        // The one left still hears of changes.
        new_ticket_in(&server, &alp);
        until(&mut first, &changed("ALP"), &[]);
        assert!(!nobody_has_open(&alp), "the watcher lives on");
        drop(first);
        wait_for("the watcher stopped", || nobody_has_open(&alp));
    }
}

/// Silence IS the contract: while nobody writes, heartbeats only — reads,
/// through the CLI and the API, included.
#[test]
fn an_idle_feed_emits_nothing() {
    let (server, alp) = beating();
    let mut client = connect(&server);
    settle_feed(&mut client, 8);
    server.world.cli(&alp).run(["list"]).ok();
    server.world.cli(&alp).run(["project", "questions"]).ok();
    for path in [
        "/api/projects/ALP/tasks",
        "/api/projects/ALP/questions",
        "/api/projects",
        "/api/questions",
        "/api/lookup?q=jvaf",
    ] {
        let reply = request(server.port, "GET", path, &[], None);
        assert_eq!(reply.status, 200, "{path}");
    }
    // Several ticks.
    assert_eq!(heartbeats(&mut client, 16), Ok(()));
    new_ticket_in(&server, &alp);
    until(&mut client, &changed("ALP"), &[changed("TCK")]);
}

/// SIGTERM ends the streams, and neither they nor the watcher hold it up.
#[test]
fn shutdown_ends_the_feed() {
    let (mut server, _) = pair();
    let mut client = connect(&server);
    server.sigterm();
    assert!(client.ends_within(LONG), "the stream ends");
    let code = server.wait_within(SHUTDOWN_DEADLINE + LONG);
    assert_eq!(code, 0);
}
