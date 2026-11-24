//! TCK-0019 end-to-end tests for `ticket serve` through the real binary
//! (plain child processes — no pty needed). Hermeticity: every server runs
//! inside a `common::World` (empty env; world HOME, registry and models
//! dir) with `$TICKET_SPA_DIR` at a world-local SPA (debug builds read `spa/dist` from
//! disk at runtime — rust-embed default — so tests must inject their own
//! asset tree instead of trusting the source tree). Every server binds
//! `--port 0` (OS-assigned, parallel-safe; the startup log prints the
//! actual port) and `--no-open`; the browser opener is exercised only
//! through the `$TICKET_BROWSER` injection hook (a recorder script — never
//! a real browser).

use crate::common;

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use tempfile::{tempdir, TempDir};

use common::serve::{http_get, request, sigterm, Reply, ServeOpts, ServeProcess, Server, Spa};
use common::World;
const PLACEHOLDER_MARKER: &str = "SPA lands in TCK-0023";

/// The standard hermetic SPA fixture: placeholder index, a hashed bundle,
/// a plain stylesheet.
fn spa_files() -> Vec<(String, String)> {
    vec![
        (
            "index.html".to_string(),
            format!("<html><body><h1>{PLACEHOLDER_MARKER}</h1></body></html>"),
        ),
        ("app.9f8e7d6c.js".to_string(), "console.log(1)".to_string()),
        ("style.css".to_string(), "body{}".to_string()),
    ]
}

/// [`spa_files`] written into `dir` (the hand-spawned servers below).
fn write_spa(dir: &Path) {
    for (name, contents) in spa_files() {
        std::fs::write(dir.join(name), contents).expect("spa file");
    }
}

/// Init a tempdir project (the binary's own init — config, db, registry
/// entry in the world registry) with the given shortcode.
fn init_project(world: &World, project: &Path, shortcode: &str) {
    world.cli(project).run(["init", shortcode]).ok();
}

/// `ticket serve --port 0 --no-open` on a fresh TCK project serving the
/// [`spa_files`] fixture (`common::serve::Server` asserts the loopback
/// startup line — the listener-level 127.0.0.1 assertion is the
/// `bind_listener_is_loopback_only` unit test).
fn opts() -> ServeOpts {
    ServeOpts::new("TCK").spa(Spa::Files(spa_files()))
}

/// `METHOD path` with no headers or body.
fn http_request(port: u16, method: &str, path: &str) -> Reply {
    request(port, method, path, &[], None)
}

/// Run `serve` to completion (error paths); returns (exit code, stderr).
pub(crate) fn serve_to_completion(
    world: &World,
    spa: Option<&Path>,
    dir: &Path,
    args: &[&str],
) -> (i32, String) {
    let mut command = world.ticket();
    if let Some(spa) = spa {
        command.env("TICKET_SPA_DIR", spa);
    }
    command.current_dir(dir).args(["serve"]).args(args);
    run_to_completion(command)
}

/// [`serve_to_completion`] for a prepared command. A server that starts
/// anyway is killed at the deadline, so a regression fails instead of
/// hanging the suite.
fn run_to_completion(mut command: std::process::Command) -> (i32, String) {
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ticket serve");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut timed_out = false;
    while child.try_wait().expect("try_wait").is_none() {
        if Instant::now() > deadline {
            timed_out = true;
            child.kill().expect("kill serve");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().expect("serve output");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!timed_out, "serve kept running; stderr: {stderr}");
    (output.status.code().unwrap_or(-1), stderr)
}

// --- static + SPA fallback -------------------------------------------------

#[test]
fn index_serves_the_placeholder_with_short_cache() {
    let server = Server::spawn(opts());
    let reply = http_get(server.port, "/");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "text/html");
    assert_eq!(reply.header("cache-control"), "public, max-age=300");
    assert!(reply.body_str().contains(PLACEHOLDER_MARKER));
}

#[test]
fn deep_route_falls_back_to_the_index_shell() {
    let server = Server::spawn(opts());
    let reply = http_get(server.port, "/board/doing");
    assert_eq!(reply.status, 200);
    assert!(reply.body_str().contains(PLACEHOLDER_MARKER));
    // History-fallback shell revalidates (spec-silent; journal Run 1
    // choice): a stale SPA after a deploy must not stick.
    assert_eq!(reply.header("cache-control"), "no-cache");
}

#[test]
fn missing_asset_with_extension_is_404() {
    let server = Server::spawn(opts());
    assert_eq!(http_get(server.port, "/missing.png").status, 404);
}

#[test]
fn hashed_and_plain_assets_get_split_cache_headers() {
    let server = Server::spawn(opts());
    let hashed = http_get(server.port, "/app.9f8e7d6c.js");
    assert_eq!(hashed.status, 200);
    assert_eq!(hashed.header("content-type"), "text/javascript");
    assert_eq!(
        hashed.header("cache-control"),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(hashed.body_str(), "console.log(1)");

    let plain = http_get(server.port, "/style.css");
    assert_eq!(plain.status, 200);
    assert_eq!(plain.header("content-type"), "text/css");
    assert_eq!(plain.header("cache-control"), "public, max-age=300");
}

#[test]
fn disk_spa_dir_serves_the_injected_tree() {
    // TICKET_SPA_DIR disk mode with a custom tree (the traversal guard is
    // unit-tested; this pins the end-to-end env wiring).
    let server = Server::spawn(opts());
    let reply = http_get(server.port, "/style.css");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body_str(), "body{}");
}

#[test]
fn health_returns_the_house_envelope() {
    let server = Server::spawn(opts());
    let reply = http_get(server.port, "/api/health");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "application/json");
    let body = reply.json();
    assert_eq!(body["ok"], Value::Bool(true));
    // TCK-nmah: health is global — versions plus the informational boot
    // project; identity and counts moved to `/api/projects/{CODE}`.
    assert_eq!(body["data"]["served"], Value::String("TCK".to_string()));
    assert!(body["data"].get("project").is_none(), "{body}");
    let versions = &body["data"]["versions"];
    assert!(versions["app"].is_string());
    assert!(versions["md_fmt"].is_u64());

    let reply = http_get(server.port, "/api/projects/TCK");
    assert_eq!(reply.status, 200);
    let body = reply.json();
    assert_eq!(body["data"]["project"], Value::String("TCK".to_string()));
    assert_eq!(body["data"]["tickets"], Value::from(0));
    assert!(body["data"]["themes"].is_u64());
    assert!(body["data"]["root"].is_string());
    assert!(body["data"]["task_dir"].is_string());
    assert!(body["data"]["schema"].is_u64());
}

// --- /api ------------------------------------------------------------------

#[test]
fn unknown_api_routes_are_envelope_404s() {
    let server = Server::spawn(opts());
    for (method, path) in [
        ("GET", "/api/nope"),
        ("POST", "/api/projects/TCK/tasks/1/wat"),
        ("GET", "/api/tasks"),
        ("GET", "/api"),
    ] {
        let reply = http_request(server.port, method, path);
        assert_eq!(reply.status, 404, "{method} {path}");
        let body = reply.json();
        assert_eq!(body["ok"], Value::Bool(false));
        assert_eq!(body["error"]["code"], Value::String("not-found".into()));
        let message = body["error"]["message"].as_str().expect("message");
        assert!(message.contains(method), "{method} {path}: {message}");
        assert!(message.contains(path), "{method} {path}: {message}");
    }
}

#[test]
fn method_misses_on_known_api_routes_are_envelope_405s() {
    // The V2 fold-in (TCK-0019 → TCK-0020): the SPA never sees a raw
    // axum error shape — a known path with an unsupported method gets
    // the house envelope with 405.
    let server = Server::spawn(opts());
    for (method, path) in [
        ("PUT", "/api/projects/TCK/tasks"),
        ("PATCH", "/api/health"),
        ("DELETE", "/api/projects/TCK/search"),
        ("GET", "/api/projects/TCK/tasks/TCK-0001/restore"),
    ] {
        let reply = http_request(server.port, method, path);
        assert_eq!(reply.status, 405, "{method} {path}");
        let body = reply.json();
        assert_eq!(body["ok"], Value::Bool(false));
        assert_eq!(
            body["error"]["code"],
            Value::String("method-not-allowed".into())
        );
        let message = body["error"]["message"].as_str().expect("message");
        assert!(message.contains(method), "{method} {path}: {message}");
        assert!(message.contains(path), "{method} {path}: {message}");
    }
}

// --- startup, project resolution, port handling -----------------------------

#[test]
fn registry_summary_lists_other_known_projects() {
    // A second registered project appears on the startup registry line.
    let world = World::new();
    let project = world.dir("project");
    let other = world.dir("other");
    let spa = world.dir("spa");
    write_spa(&spa);
    init_project(&world, &project, "TCK");
    init_project(&world, &other, "ALP");

    let mut command = world.ticket();
    command
        .env("TICKET_SPA_DIR", &spa)
        .current_dir(&project)
        .args(["serve", "--port", "0", "--no-open"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn serve");
    let stderr = child.stderr.take().expect("stderr");
    let mut reader = BufReader::new(stderr);
    let mut line = String::new();
    reader.read_line(&mut line).expect("startup line");
    let mut registry_line = String::new();
    reader.read_line(&mut registry_line).expect("registry line");
    let _ = child.kill();
    let _ = child.wait();
    // The registry stores canonical paths (macOS tempdirs canonicalize
    // /var → /private/var) — compare against the canonicalized form.
    let canonical_other = other.canonicalize().expect("canonicalize other");
    assert!(
        registry_line.contains(&format!("ALP ({})", canonical_other.display())),
        "second project missing from: {registry_line:?}"
    );
}

/// TCK-rcvp: a `TICKET_ACTOR` that names an agent makes every click its
/// own, so `serve` says so once; any other actor is silent.
#[test]
fn an_agent_ticket_actor_is_warned_about_at_startup() {
    for (actor, warned) in [("agent:codex", true), ("Ada", false)] {
        let world = World::new();
        let project = world.dir("project");
        let spa = world.dir("spa");
        write_spa(&spa);
        init_project(&world, &project, "TCK");
        let mut child = world
            .ticket()
            .env("TICKET_SPA_DIR", &spa)
            .env("TICKET_ACTOR", actor)
            .current_dir(&project)
            .args(["serve", "--port", "0", "--no-open"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn serve");
        let mut stderr = BufReader::new(child.stderr.take().expect("stderr"));
        let mut startup = String::new();
        stderr.read_line(&mut startup).expect("startup line");
        let port: u16 = startup
            .rsplit(':')
            .next()
            .and_then(|tail| tail.trim().parse().ok())
            .expect("port");
        // Answering means the startup lines are all out.
        assert_eq!(http_get(port, "/api/health").status, 200);
        sigterm(&child);
        let mut rest = String::new();
        stderr.read_to_string(&mut rest).expect("stderr");
        child.wait().expect("wait");
        let line = "warning: TICKET_ACTOR names an agent; web UI writes will be recorded as it";
        assert_eq!(rest.lines().any(|got| got == line), warned, "{rest}");
    }
}

// --- TCK-ej25: serve outside a project ---------------------------------------

/// `ticket serve` in `cwd`, which holds no project: the startup line must
/// read `ticket serve · all · …` ([`ServeProcess::start`] asserts it).
fn serve_all(world: &World, cwd: &Path) -> ServeProcess {
    serve_opts(world, cwd, &ServeOpts::new("all"))
}

fn serve_opts(world: &World, cwd: &Path, opts: &ServeOpts) -> ServeProcess {
    let spa = world.dir("spa");
    write_spa(&spa);
    ServeProcess::start(world, cwd, &spa, opts)
}

/// `/api/health` data; `served` must be present even when it is null.
fn served(port: u16) -> Value {
    let health = http_get(port, "/api/health");
    assert_eq!(health.status, 200);
    let body = health.json();
    body["data"]
        .get("served")
        .unwrap_or_else(|| panic!("no `served` in {body}"))
        .clone()
}

/// The shortcodes `/api/projects` lists.
fn listed(port: u16) -> Vec<String> {
    let reply = http_get(port, "/api/projects");
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    reply.json()["data"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["shortcode"].as_str().expect("code").to_string())
        .collect()
}

#[test]
fn serve_outside_a_project_serves_every_registered_project() {
    let world = World::new();
    let alpine = world.dir("alpine");
    let kite = world.dir("kite");
    init_project(&world, &alpine, "ALP");
    init_project(&world, &kite, "KITE");
    let mut server = serve_all(&world, &world.dir("nowhere"));
    let port = server.port;

    assert_eq!(served(port), Value::Null);
    assert_eq!(listed(port), ["ALP", "KITE"]);
    // With no boot project the registry line leaves nothing out.
    for (code, root) in [("ALP", &alpine), ("KITE", &kite)] {
        let entry = format!("{code} ({})", root.canonicalize().unwrap().display());
        assert!(
            server.registry_line.contains(&entry),
            "{code} missing from: {:?}",
            server.registry_line
        );
        // Reads and writes reach each project by its code…
        let reply = http_get(port, &format!("/api/projects/{code}"));
        assert_eq!(reply.status, 200, "{}", reply.body_str());
        assert_eq!(reply.json()["data"]["project"], Value::from(code));
        let created = request(
            port,
            "POST",
            &format!("/api/projects/{code}/tasks"),
            &[],
            Some(r#"{"title":"From nowhere"}"#),
        );
        assert_eq!(created.status, 200, "{}", created.body_str());
    }
    // …an unknown code is still a 404, and `all` is not a project.
    for code in ["NOPE", "all"] {
        let reply = http_get(port, &format!("/api/projects/{code}"));
        assert_eq!(reply.status, 404, "{code}: {}", reply.body_str());
    }
    assert_eq!(http_get(port, "/").status, 200);

    server.sigterm();
    assert_eq!(server.wait_within(Duration::from_secs(5)), 0);
}

#[test]
fn serve_outside_a_project_starts_with_an_empty_registry() {
    let world = World::new();
    let server = serve_all(&world, &world.dir("nowhere"));
    assert_eq!(served(server.port), Value::Null);
    assert_eq!(listed(server.port), [] as [&str; 0]);
    assert_eq!(server.registry_line, "registry: none\n");

    // A project initialized afterwards needs no restart.
    init_project(&world, &world.dir("late"), "LATE");
    assert_eq!(listed(server.port), ["LATE"]);
    assert_eq!(http_get(server.port, "/api/projects/LATE").status, 200);
}

/// A linked git worktree whose main checkout has no project is the same
/// "nothing here" — even inside an enclosing project, which the walk-up
/// never adopts. An invalid `TICKET_WORKTREE` stays an error there.
#[test]
fn serve_in_a_git_worktree_without_a_project_starts() {
    let world = World::new();
    let outer = world.dir("outer");
    init_project(&world, &outer, "OUT");
    let gitdir = world.dir("main/.git/worktrees/wt");
    std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
    let worktree = world.dir("outer/wt");
    std::fs::write(
        worktree.join(".git"),
        format!("gitdir: {}\n", gitdir.display()),
    )
    .unwrap();
    let sub = world.dir("outer/wt/src");

    let server = serve_all(&world, &sub);
    assert_eq!(served(server.port), Value::Null);
    assert_eq!(listed(server.port), ["OUT"]);
    drop(server);

    let local = ServeOpts::new("all").env("TICKET_WORKTREE", "local");
    let server = serve_opts(&world, &sub, &local);
    assert_eq!(served(server.port), Value::Null);
    drop(server);

    let mut command = world.ticket();
    command
        .env("TICKET_WORKTREE", "bogus")
        .current_dir(&sub)
        .args(["serve", "--port", "0", "--no-open"]);
    let (code, stderr) = run_to_completion(command);
    assert_eq!(code, 1, "stderr: {stderr}");
    assert!(stderr.contains("TICKET_WORKTREE"), "stderr: {stderr}");
}

#[test]
fn serve_outside_a_project_starts_with_an_unreadable_registry() {
    let world = World::new();
    let project = world.dir("project");
    init_project(&world, &project, "TCK");
    std::fs::write(world.registry_path(), "not = [toml").unwrap();

    let server = serve_all(&world, &world.dir("nowhere"));
    assert_eq!(served(server.port), Value::Null);
    assert!(
        server.registry_line.starts_with("registry: unavailable ("),
        "{:?}",
        server.registry_line
    );
    // The error reaches the picker; it is not an empty list.
    let reply = http_get(server.port, "/api/projects");
    assert_eq!(reply.status, 500, "{}", reply.body_str());
    let body = reply.json();
    assert_eq!(body["ok"], Value::Bool(false));
    assert!(
        body["error"]["message"]
            .as_str()
            .expect("message")
            .contains("projects.toml"),
        "{body}"
    );
    drop(server);

    // Inside a project it is the error it always was.
    let (code, stderr) = serve_to_completion(&world, None, &project, &["--port", "0", "--no-open"]);
    assert_eq!(code, 1, "stderr: {stderr}");
    assert!(stderr.contains("projects.toml"), "stderr: {stderr}");
}

#[test]
fn an_unregistered_boot_project_is_still_served() {
    let world = World::new();
    let project = world.dir("project");
    init_project(&world, &project, "TCK");
    let empty = world.root().join("empty.toml");
    let opts = ServeOpts::new("TCK").env("TICKET_REGISTRY", empty.to_str().unwrap());
    let server = serve_opts(&world, &project, &opts);
    assert_eq!(served(server.port), Value::from("TCK"));
    assert_eq!(listed(server.port), [] as [&str; 0]);
    assert_eq!(http_get(server.port, "/api/projects/TCK").status, 200);
}

/// Only "nothing here" starts without a project; every other resolution
/// failure still exits 1.
#[test]
fn every_other_resolution_failure_still_exits_1() {
    let world = World::new();
    init_project(&world, &world.dir("good"), "GOOD");
    let nowhere = world.dir("nowhere");
    let fails = |cwd: &Path, args: &[&str], project_env: Option<&str>, needle: &str| {
        let mut command = world.ticket();
        command
            .current_dir(cwd)
            .args(["serve", "--port", "0", "--no-open"])
            .args(args);
        if let Some(code) = project_env {
            command.env("TICKET_PROJECT", code);
        }
        let (code, stderr) = run_to_completion(command);
        assert_eq!(code, 1, "{args:?} {project_env:?}: {stderr}");
        assert!(stderr.contains(needle), "{needle:?} not in {stderr}");
    };

    // A named project that is unknown, from anywhere.
    fails(&nowhere, &["--project", "NOPE"], None, "unknown project");
    fails(&nowhere, &[], Some("NOPE"), "unknown project");
    fails(&nowhere, &[], Some(""), "unknown project");

    // A named project whose files are gone (also `not-found`).
    let gone = world.dir("gone");
    init_project(&world, &gone, "GONE");
    std::fs::remove_dir_all(gone.join(".ticket")).unwrap();
    fails(&nowhere, &["--project", "GONE"], None, "is registered at");

    // A project in the working directory that cannot be opened.
    let broken = world.dir("broken");
    init_project(&world, &broken, "BRK");
    std::fs::write(broken.join(".ticket/config.toml"), "not = [toml").unwrap();
    fails(&broken, &[], None, "config.toml");

    let corrupt = world.dir("corrupt");
    init_project(&world, &corrupt, "COR");
    for name in ["ticket.db-wal", "ticket.db-shm"] {
        let _ = std::fs::remove_file(corrupt.join(".ticket").join(name));
    }
    std::fs::write(corrupt.join(".ticket/ticket.db"), "x".repeat(8192)).unwrap();
    fails(&corrupt, &[], None, "not a database");

    let newer = world.dir("newer");
    init_project(&world, &newer, "NEW");
    rusqlite::Connection::open(newer.join(".ticket/ticket.db"))
        .and_then(|conn| conn.pragma_update(None, "user_version", 9999))
        .expect("bump the schema version");
    fails(&newer, &[], None, "schema version");
}

/// A `.ticket` the process may not look into is not "nothing here".
#[cfg(unix)]
#[test]
fn an_unreadable_project_directory_exits_1() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new();
    let project = world.dir("project");
    init_project(&world, &project, "TCK");
    let hidden = project.join(".ticket");
    let mode = |bits| {
        std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    mode(0o000);
    if std::fs::metadata(hidden.join("config.toml")).is_ok() {
        eprintln!("skipping: permissions do not bind this user (root)");
        mode(0o755);
        return;
    }
    let mut command = world.ticket();
    command
        .current_dir(&project)
        .args(["serve", "--port", "0", "--no-open"]);
    let (code, stderr) = run_to_completion(command);
    mode(0o755);
    assert_eq!(code, 1, "stderr: {stderr}");
    assert!(stderr.contains("permission denied"), "stderr: {stderr}");
}

#[test]
fn addr_in_use_is_a_friendly_error_naming_the_port() {
    let world = World::new();
    let project = world.dir("project");
    let spa = world.dir("spa");
    write_spa(&spa);
    init_project(&world, &project, "TCK");

    let squatter = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("occupy an ephemeral port");
    let port = squatter.local_addr().expect("addr").port();

    let (code, stderr) =
        serve_to_completion(&world, Some(&spa), &project, &["--port", &port.to_string()]);
    assert_eq!(code, 1);
    assert!(stderr.contains("already in use"), "stderr: {stderr}");
    assert!(stderr.contains("--port"), "stderr: {stderr}");
    assert!(
        stderr.contains(&format!("lsof -i :{port}")),
        "stderr: {stderr}"
    );
}

// --- lifecycle ----------------------------------------------------------------

#[cfg(unix)]
#[test]
fn sigterm_drains_the_inflight_request_and_exits_cleanly() {
    // The stub delay hook holds an /api request in flight across SIGTERM:
    // it must complete (drain) and the server must exit 0 within 2 s of
    // the signal — a 1 s stub leaves ample headroom under the deadline.
    let mut server = Server::spawn(opts().env("TICKET_SERVE_SLOW_MS", "1000"));
    let port = server.port;
    let requester = thread::spawn(move || {
        let started = Instant::now();
        // An unrouted /api path — the fallback honors the delay hook.
        let reply = http_get(port, "/api/not-a-route");
        assert_eq!(reply.status, 404);
        started
    });

    thread::sleep(Duration::from_millis(150)); // let the request go in-flight
    let signalled = Instant::now();
    server.sigterm();

    // The in-flight reply arrives (drained), THEN the process exits 0.
    let started = requester.join().expect("request thread");
    assert!(
        started.elapsed() >= Duration::from_millis(800),
        "reply was not held by the stub delay"
    );
    let code = server.wait_within(Duration::from_secs(2));
    assert_eq!(code, 0);
    assert!(
        signalled.elapsed() < Duration::from_millis(1900),
        "exit took {:?} after SIGTERM — over the 2 s budget",
        signalled.elapsed()
    );
}

#[cfg(unix)]
#[test]
fn ctrl_c_and_plain_sigterm_exit_zero() {
    let mut server = Server::spawn(opts());
    // Sub-second: the signal lands on a server that has been up a moment
    // (an idle steady state, not a race with startup).
    thread::sleep(Duration::from_millis(100));
    server.sigterm();
    let code = server.wait_within(Duration::from_secs(2));
    assert_eq!(code, 0);
}

#[cfg(unix)]
#[test]
fn idle_server_outlives_the_shutdown_deadline() {
    // V1 regression (Run 3): the 2 s deadline used to start counting at
    // server START, so an idle serve self-terminated at ~2 s with exit 0
    // and a bogus "exceeded the 2s deadline" warning. The steady state
    // has NO deadline: 3.5 s in — well past 2 s — the server is still
    // alive and still serving, and only SIGTERM stops it, cleanly and
    // quickly even this long after startup.
    let mut server = Server::spawn(opts());

    // Deliberate (TCK-9zgt keeps it): the probe IS elapsed time — it must
    // outlive the 2 s shutdown budget to prove there is no startup deadline.
    thread::sleep(Duration::from_millis(3500));

    assert!(
        server.child().try_wait().expect("try_wait").is_none(),
        "serve died on its own within 3.5 s — the shutdown deadline is bounding uptime (V1)"
    );
    let reply = http_get(server.port, "/api/health");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "application/json");

    let signalled = Instant::now();
    server.sigterm();
    let code = server.wait_within(Duration::from_secs(2));
    assert_eq!(code, 0);
    assert!(
        signalled.elapsed() < Duration::from_millis(1900),
        "exit took {:?} after a late SIGTERM — over the 2 s budget",
        signalled.elapsed()
    );
}

// --- browser opener -------------------------------------------------------------

/// A recorder "browser" plus the tempdir keeping its script on disk: it
/// writes the URL it was handed to `marker` (the `$TICKET_BROWSER`
/// injection hook — never a real browser in tests).
#[cfg(unix)]
struct Recorder {
    script: std::path::PathBuf,
    _dir: TempDir,
}

#[cfg(unix)]
fn recorder(marker: &Path) -> Recorder {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().expect("recorder tempdir");
    let script = dir.path().join("recorder.sh");
    let script_body = format!("#!/bin/sh\nprintf '%s' \"$1\" > \"{}\"\n", marker.display());
    std::fs::write(&script, script_body).expect("recorder script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("recorder executable");
    Recorder { script, _dir: dir }
}

#[cfg(unix)]
#[test]
fn no_open_suppresses_the_browser() {
    let marker_dir = tempdir().expect("marker tempdir");
    let marker = marker_dir.path().join("opened.txt");
    let recorder = recorder(&marker);
    let _server = Server::spawn(opts().env(
        "TICKET_BROWSER",
        recorder.script.to_str().expect("utf8 path"),
    ));
    // An absence check: give an (unwanted) opener the time the positive
    // test's poll normally needs to see the marker appear.
    thread::sleep(Duration::from_millis(400));
    assert!(
        !marker.exists(),
        "--no-open must suppress the opener entirely"
    );
}

#[cfg(unix)]
#[test]
fn ticket_browser_injection_receives_the_url() {
    let marker_dir = tempdir().expect("marker tempdir");
    let marker = marker_dir.path().join("opened.txt");
    let recorder = recorder(&marker);
    let mut server = Server::spawn(
        opts()
            .env(
                "TICKET_BROWSER",
                recorder.script.to_str().expect("utf8 path"),
            )
            .open(),
    );
    // The opener spawns at startup; poll briefly for the marker.
    let deadline = Instant::now() + Duration::from_secs(2);
    while !marker.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(25));
    }
    let opened = std::fs::read_to_string(&marker).expect("recorder marker");
    assert!(
        opened.starts_with("http://127.0.0.1:"),
        "opener got {opened:?}"
    );
    assert!(
        opened.ends_with(&server.port.to_string()),
        "opener got {opened:?}, expected the bound port {}",
        server.port
    );
    // Tidy shutdown still works alongside the spawned recorder child.
    server.sigterm();
    let code = server.wait_within(Duration::from_secs(2));
    assert_eq!(code, 0);
}

// --- TCK-0031 W1 verification: the early-signal window is closed -------------------

/// TCK-0019's W1 (a signal right after the startup line hit the default
/// disposition pre-hardening — observed 3/25 runs) vs TCK-0020's fix
/// (the shutdown handlers are constructed BEFORE the startup log is
/// printed): signal at the fastest the harness can react — the instant
/// the startup line arrives — across a burst, and every run must be
/// CAPTURED: graceful drain, exit 0, exactly one `ticket serve stopped`.
/// Residual (documented, benign): a signal before serve() constructs the
/// handlers kills a process that owns no announced listener yet — nothing
/// to drain, no hang, no zombie.
#[test]
#[cfg(unix)]
fn signal_immediately_after_the_startup_line_is_always_captured() {
    for run in 0..10 {
        let world = World::new();
        let project = world.dir("project");
        let spa = world.dir("spa");
        write_spa(&spa);
        init_project(&world, &project, "TCK");
        let mut child = world
            .ticket()
            .env("TICKET_SPA_DIR", &spa)
            .current_dir(&project)
            .args(["serve", "--port", "0", "--no-open"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn serve");
        let mut stderr = BufReader::new(child.stderr.take().expect("stderr"));
        let mut startup = String::new();
        stderr.read_line(&mut startup).expect("startup line");
        assert!(startup.contains("ticket serve · TCK · http://127.0.0.1:"));
        // Fastest possible reaction: signal NOW, before anything else.
        sigterm(&child);
        let mut stdout = child.stdout.take().expect("stdout");
        let mut out = String::new();
        stdout.read_to_string(&mut out).expect("read stdout");
        let status = child.wait().expect("wait");
        assert_eq!(
            status.code(),
            Some(0),
            "run {run}: a signal right after the startup line must drain \
             cleanly; stdout: {out:?}"
        );
        assert_eq!(
            out, "ticket serve stopped\n",
            "run {run}: exactly the one stop line"
        );
    }
}
