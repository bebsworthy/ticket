//! TCK-st5d: the cross-project questions inbox, `GET /api/questions` —
//! rows and counts of every project, and what it does about the ones it
//! cannot read. The CLI twin is `cli::project`; the strict query is
//! `api::errors`; the `Host`/`Origin` boundary is `guard`.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::common;
use common::api::dump_db_raw;
use common::serve::{
    http_get, request, request_bytes, ServeOpts, ServeProcess, Server, SHUTDOWN_DEADLINE,
};
use common::World;
use fs2::FileExt;
use serde_json::{json, Value};

/// Far more than any answer may take; waits end on their condition.
const GENEROUS: Duration = Duration::from_secs(60);

/// The inbox. A machine too loaded to read a healthy project within the
/// bound is not what these tests are about: ask again (`HUNG` never
/// answers, on purpose).
fn inbox(port: u16, query: &str) -> Value {
    let deadline = Instant::now() + GENEROUS;
    loop {
        let reply = http_get(port, &format!("/api/questions{query}"));
        assert_eq!(reply.status, 200, "{}", reply.body_str());
        assert_eq!(reply.header("cache-control"), "no-store");
        let body = reply.json();
        assert_eq!(body["ok"], json!(true));
        let data = body["data"].clone();
        let late = data["projects"]
            .as_array()
            .expect("projects")
            .iter()
            .any(|project| {
                let message = project["error"]["message"].as_str().unwrap_or_default();
                project["shortcode"] != "HUNG" && message.contains("did not answer")
            });
        if !late {
            return data;
        }
        assert!(Instant::now() < deadline, "{data}");
    }
}

/// The `projects` entry of `code`.
fn project<'a>(data: &'a Value, code: &str) -> &'a Value {
    data["projects"]
        .as_array()
        .expect("projects")
        .iter()
        .find(|project| project["shortcode"] == code)
        .unwrap_or_else(|| panic!("no {code} in {data}"))
}

/// `(project, question)` per row, in order.
fn rows(data: &Value) -> Vec<(String, String)> {
    let rows = data["rows"].as_array().expect("rows");
    assert_eq!(data["total"], json!(rows.len()), "{data}");
    assert_eq!(data["shown"], json!(rows.len()), "{data}");
    rows.iter()
        .map(|row| {
            (
                row["project"].as_str().expect("project").to_string(),
                row["question"].as_str().expect("question").to_string(),
            )
        })
        .collect()
}

fn pair(code: &str, question: &str) -> (String, String) {
    (code.to_string(), question.to_string())
}

fn post(port: u16, path: &str, body: Value) -> Value {
    let reply = request(
        port,
        "POST",
        path,
        &[("content-type", "application/json")],
        Some(&body.to_string()),
    );
    assert_eq!(reply.status, 200, "{path}: {}", reply.body_str());
    reply.json()["data"].clone()
}

fn ticket(port: u16, code: &str, title: &str, status: &str) -> String {
    let data = post(
        port,
        &format!("/api/projects/{code}/tasks"),
        json!({"title": title, "status": status}),
    );
    data["ticket"]["id"].as_str().expect("id").to_string()
}

/// Ask `question` on ticket `id`; the question's id.
fn ask(port: u16, code: &str, id: &str, question: &str) -> String {
    let data = post(
        port,
        &format!("/api/projects/{code}/tasks/{id}/questions"),
        json!({"question": question}),
    );
    data["rows"][0]["id"].as_str().expect("id").to_string()
}

/// Set a question's date: a real one has one-second precision. Any later
/// op on the ticket sets it back.
fn stamp(root: &Path, qid: &str, date: &str) {
    rusqlite::Connection::open(root.join(".ticket/ticket.db"))
        .expect("open database")
        .execute("UPDATE questions SET date = ?1 WHERE id = ?2", [date, qid])
        .expect("stamp the question");
}

/// `ticket serve` in `cwd` of an existing world.
fn serve(world: &World, cwd: &Path, opts: &ServeOpts) -> ServeProcess {
    let spa = world.dir("spa");
    std::fs::write(spa.join("index.html"), "<html>spa</html>").expect("spa index");
    ServeProcess::start(world, cwd, &spa, opts)
}

/// A world project with one ticket and one open question, over the CLI.
fn cli_project(world: &World, dir: &str, code: &str, question: &str) -> PathBuf {
    let root = world.dir(dir);
    world.cli(&root).run(["init", code]).ok();
    let out = world.cli(&root).run(["task", "new", "T"]);
    let id = out.ok().stdout.lines().next().expect("id line");
    world
        .cli(&root)
        .stdin(format!("# {question}\n"))
        .run(["task", id, "question", "add"])
        .ok();
    root
}

/// Two projects: every field of every row is the per-project inbox's plus
/// `project`, oldest first across projects; the counts are the live ones
/// whatever `status` asks for.
#[test]
fn rows_and_counts_of_every_project() {
    let server = Server::spawn(ServeOpts::new("TCK").project("ALP", "second"));
    let port = server.port;
    let (tck, alp) = (server.root.clone(), server.extra_roots[0].clone());
    let a = ticket(port, "TCK", "A", "doing");
    ticket(port, "TCK", "B", "todo");
    ticket(port, "TCK", "C", "idea");
    ticket(port, "TCK", "D", "done");
    let gone = ticket(port, "TCK", "E", "doing");
    let reply = request_bytes(
        port,
        "DELETE",
        &format!("/api/projects/TCK/tasks/{gone}"),
        &[],
        None,
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let x = ticket(port, "ALP", "X", "backlog");

    let third = ask(port, "TCK", &a, "third?");
    let first = ask(port, "ALP", &x, "first?");
    // Same stamp: shortcode, then each project's own order.
    let ties = [
        ask(port, "TCK", &a, "tie tck 1?"),
        ask(port, "TCK", &a, "tie tck 2?"),
    ];
    let tie = ask(port, "ALP", &x, "tie alp?");
    let answered = ask(port, "TCK", &a, "answered?");
    post(
        port,
        &format!("/api/projects/TCK/tasks/{a}/questions/{answered}/answer"),
        json!({"text": "yes"}),
    );
    let flagged = ask(port, "ALP", &x, "flagged?");
    post(
        port,
        &format!("/api/projects/ALP/tasks/{x}/questions/{flagged}/clarify"),
        json!({"note": "which one?"}),
    );
    stamp(&tck, &answered, "2026-01-01T00:00:00Z");
    stamp(&alp, &first, "2026-01-01T00:00:01Z");
    stamp(&tck, &ties[0], "2026-01-01T00:00:02Z");
    stamp(&tck, &ties[1], "2026-01-01T00:00:02Z");
    stamp(&alp, &tie, "2026-01-01T00:00:02Z");
    stamp(&tck, &third, "2026-01-01T00:00:03Z");
    stamp(&alp, &flagged, "2026-01-01T00:00:04Z");

    let data = inbox(port, "");
    let open = [
        pair("ALP", "first?"),
        pair("ALP", "tie alp?"),
        pair("TCK", "tie tck 1?"),
        pair("TCK", "tie tck 2?"),
        pair("TCK", "third?"),
        pair("ALP", "flagged?"),
    ];
    assert_eq!(rows(&data), open);
    assert_eq!(
        data["projects"],
        json!([
            {"shortcode": "TCK", "open": 3, "doing": 1, "to_decide": 3, "error": null},
            {"shortcode": "ALP", "open": 1, "doing": 0, "to_decide": 2, "error": null},
        ])
    );

    // Row for row the per-project inbox, plus `project`.
    for code in ["TCK", "ALP"] {
        let mut own = http_get(port, &format!("/api/projects/{code}/questions")).json()["data"]
            ["rows"]
            .clone();
        for row in own.as_array_mut().expect("rows") {
            row["project"] = json!(code);
        }
        let theirs: Vec<Value> = data["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .filter(|row| row["project"] == code)
            .cloned()
            .collect();
        assert_eq!(json!(theirs), own, "{code}");
    }

    let both = inbox(port, "?status=answered&status=open");
    assert_eq!(rows(&both)[0], pair("TCK", "answered?"));
    assert_eq!(rows(&both).len(), open.len() + 1);
    assert_eq!(both["projects"], data["projects"], "counts ignore status");
    let answered = inbox(port, "?status=answered");
    assert_eq!(rows(&answered), [pair("TCK", "answered?")]);
    assert_eq!(answered["projects"], data["projects"]);
    assert!(rows(&inbox(port, "?status=resolved")).is_empty());
}

/// A project that vanished, one with a corrupt database and one without
/// any are errors beside the others, and nothing is created in them.
#[test]
fn unreadable_projects_never_hide_the_others() {
    let world = World::new();
    let good = cli_project(&world, "good", "GOOD", "Still here?");
    let gone = cli_project(&world, "gone", "GONE", "Lost?");
    let corrupt = cli_project(&world, "corrupt", "BAD", "Garbled?");
    let empty = cli_project(&world, "empty", "NODB", "Missing?");
    let moved = cli_project(&world, "renamed", "OLD", "Renamed?");
    let remove_db = |root: &Path| {
        for name in ["ticket.db", "ticket.db-wal", "ticket.db-shm"] {
            let _ = std::fs::remove_file(root.join(".ticket").join(name));
        }
    };
    std::fs::remove_dir_all(&gone).expect("remove project");
    remove_db(&corrupt);
    std::fs::write(corrupt.join(".ticket/ticket.db"), "garbage ".repeat(1000)).expect("corrupt");
    remove_db(&empty);
    let config = moved.join(".ticket/config.toml");
    let text = std::fs::read_to_string(&config).expect("config");
    std::fs::write(&config, text.replace("OLD", "NEW")).expect("config");
    let before = dump_db_raw(&good);

    // From outside any project: no boot project either.
    let server = serve(&world, world.root(), &ServeOpts::new("all"));
    for _ in 0..2 {
        let data = inbox(server.port, "");
        assert_eq!(rows(&data), [pair("GOOD", "Still here?")]);
        let codes: Vec<&Value> = data["projects"]
            .as_array()
            .expect("projects")
            .iter()
            .map(|project| &project["shortcode"])
            .collect();
        assert_eq!(codes, ["GOOD", "GONE", "BAD", "NODB", "OLD"]);
        for (code, kind, says) in [
            ("GONE", "not-found", "config.toml is missing"),
            ("BAD", "storage", "ticket.db"),
            ("NODB", "not-found", "no database at"),
            ("OLD", "conflict", "declares shortcode \"NEW\""),
        ] {
            let entry = project(&data, code);
            assert_eq!(entry["error"]["code"], kind, "{entry}");
            let message = entry["error"]["message"].as_str().expect("message");
            assert!(message.contains(says), "{code}: {message}");
            for count in ["open", "doing", "to_decide"] {
                assert_eq!(entry[count], Value::Null, "{entry}");
            }
        }
        assert_eq!(project(&data, "GOOD")["to_decide"], json!(1));
    }
    assert!(!gone.exists());
    assert!(!empty.join(".ticket/ticket.db").exists());
    assert_eq!(dump_db_raw(&good), before, "reading wrote nothing");

    // A registry that cannot be read is the request's own error.
    std::fs::write(world.registry_path(), "not = [toml").expect("registry");
    let reply = http_get(server.port, "/api/questions");
    assert!(reply.status >= 400, "{}", reply.body_str());
    assert_eq!(reply.json()["ok"], json!(false));
    let message = reply.json()["error"]["message"].to_string();
    assert!(message.contains("projects.toml"), "{message}");
}

/// A project whose handle a long request holds still answers with its rows.
#[test]
fn a_busy_project_still_answers() {
    let server = Server::spawn(
        ServeOpts::new("TCK")
            .project("ALP", "second")
            .env("TICKET_TEST_SERVER_LOCK_WAIT_MS", "120000"),
    );
    let port = server.port;
    let id = ticket(port, "TCK", "Busy", "todo");
    let busy = ask(port, "TCK", &id, "Busy?");
    let other = ticket(port, "ALP", "Idle", "todo");
    let idle = ask(port, "ALP", &other, "Idle?");
    stamp(&server.root, &busy, "2026-01-01T00:00:00Z");
    stamp(&server.extra_roots[0], &idle, "2026-01-01T00:00:01Z");

    // The mirror lock is ours, so the write below parks on it holding the
    // project's handle.
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(server.root.join(".ticket/ticket.db-mirror.lock"))
        .expect("lock file");
    lock.lock_exclusive().expect("mirror lock");
    let writer = std::thread::spawn(move || {
        post(port, "/api/projects/TCK/tasks", json!({"title": "Parked"}))
    });
    wait_until_busy(port);

    let data = inbox(port, "");
    assert_eq!(rows(&data), [pair("TCK", "Busy?"), pair("ALP", "Idle?")]);
    assert_eq!(project(&data, "TCK")["error"], Value::Null);
    assert!(!writer.is_finished(), "the project was busy all along");

    FileExt::unlock(&lock).expect("unlock");
    writer.join().expect("the write goes through");
}

/// Until a request that needs TCK's handle gets no answer.
fn wait_until_busy(port: u16) {
    let deadline = Instant::now() + GENEROUS;
    while Instant::now() < deadline {
        let mut probe = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        probe
            .set_read_timeout(Some(Duration::from_millis(500)))
            .expect("timeout");
        probe
            .write_all(b"GET /api/projects/TCK HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .expect("write");
        match probe.read(&mut [0u8; 1]) {
            Ok(_answered) => {}
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return,
            // A reset under load says nothing about the handle.
            Err(_) => {}
        }
    }
    panic!("the handle never became busy");
}

/// A project that hangs (here: a config that blocks whoever reads it, like
/// a dead network mount) is reported at the deadline, every time, and
/// neither the others nor the shutdown wait for it.
#[cfg(unix)]
#[test]
fn a_hanging_project_is_bounded() {
    let world = World::new();
    cli_project(&world, "good", "GOOD", "Still here?");
    let hung = cli_project(&world, "hung", "HUNG", "Never?");
    let config = hung.join(".ticket/config.toml");
    std::fs::remove_file(&config).expect("rm config");
    let made = world
        .command("mkfifo")
        .arg(&config)
        .status()
        .expect("mkfifo");
    assert!(made.success());

    let mut server = serve(&world, world.root(), &ServeOpts::new("all"));
    for _ in 0..3 {
        let data = inbox(server.port, "");
        assert_eq!(rows(&data), [pair("GOOD", "Still here?")]);
        let error = &project(&data, "HUNG")["error"];
        assert_eq!(error["code"], "storage", "{error}");
        let message = error["message"].as_str().expect("message");
        assert!(message.contains("HUNG did not answer"), "{message}");
    }
    server.sigterm();
    let code = server.wait_within(SHUTDOWN_DEADLINE + GENEROUS);
    assert_eq!(code, 0, "the hung read does not keep the server");
}

/// An unregistered boot project is in the inbox, after the registry's.
#[test]
fn an_unregistered_boot_project_is_included() {
    let world = World::new();
    let boot = cli_project(&world, "boot", "BOOT", "Unregistered?");
    cli_project(&world, "other", "OTH", "Registered?");
    let server = serve(&world, &boot, &ServeOpts::new("BOOT"));
    let codes = |port: u16| -> Vec<String> {
        inbox(port, "")["projects"]
            .as_array()
            .expect("projects")
            .iter()
            .map(|project| project["shortcode"].as_str().expect("code").to_string())
            .collect()
    };
    assert_eq!(codes(server.port), ["BOOT", "OTH"], "registry order, once");

    world
        .cli(world.root())
        .run(["project", "unregister", "BOOT"])
        .ok();
    assert_eq!(codes(server.port), ["OTH", "BOOT"]);
    let data = inbox(server.port, "");
    assert_eq!(rows(&data).len(), 2);
    assert_eq!(project(&data, "BOOT")["to_decide"], json!(1));
}

/// No boot project, and no project at all.
#[test]
fn an_empty_registry_is_an_empty_inbox() {
    let world = World::new();
    let server = serve(&world, world.root(), &ServeOpts::new("all"));
    assert_eq!(
        inbox(server.port, ""),
        json!({"projects": [], "rows": [], "total": 0, "shown": 0})
    );
}

/// A project the server has open, then moved, removed or replaced: an
/// error, never rows that answering would not reach.
#[test]
fn a_moved_or_replaced_project_is_an_error() {
    let world = World::new();
    let first = cli_project(&world, "first", "TCK", "Before?");
    let server = serve(&world, world.root(), &ServeOpts::new("all"));
    let port = server.port;
    let error = |port: u16| project(&inbox(port, ""), "TCK")["error"].clone();

    // Not open here yet: whatever the registry names is read.
    assert_eq!(rows(&inbox(port, "")), [pair("TCK", "Before?")]);
    assert_eq!(http_get(port, "/api/projects/TCK").status, 200);
    assert_eq!(rows(&inbox(port, "")), [pair("TCK", "Before?")]);

    let second = world.root().join("second");
    std::fs::rename(&first, &second).expect("move");
    assert_eq!(error(port)["code"], "not-found", "its root vanished");
    assert!(rows(&inbox(port, "")).is_empty());
    world
        .cli(world.root())
        .run(["project", "unregister", "TCK"])
        .ok();
    world.cli(&second).run(["project", "register"]).ok();
    assert_eq!(error(port)["code"], "conflict", "it moved");
    let message = error(port)["message"].to_string();
    assert!(message.contains("restart `ticket serve`"), "{message}");

    // Back in place, but another database.
    std::fs::rename(&second, &first).expect("move back");
    world
        .cli(world.root())
        .run(["project", "unregister", "TCK"])
        .ok();
    world.cli(&first).run(["project", "register"]).ok();
    assert_eq!(rows(&inbox(port, "")), [pair("TCK", "Before?")]);
    let db = first.join(".ticket/ticket.db");
    std::fs::rename(&db, first.join(".ticket/old.db")).expect("move database");
    std::fs::copy(first.join(".ticket/old.db"), &db).expect("another database");
    assert_eq!(error(port)["code"], "conflict", "its database was replaced");
}
