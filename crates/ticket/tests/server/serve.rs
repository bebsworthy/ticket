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

use common::serve::{http_get, request, sigterm, Reply, ServeOpts, Server, Spa};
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
fn serve_to_completion(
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
    let output = command.output().expect("spawn ticket serve");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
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

#[test]
fn serve_without_a_project_is_the_standard_resolution_error() {
    let world = World::new();
    let nowhere = world.dir("nowhere");
    let (code, stderr) = serve_to_completion(&world, None, &nowhere, &["--port", "0"]);
    assert_eq!(code, 1);
    assert!(
        stderr.contains("no Ticket project found"),
        "stderr: {stderr}"
    );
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
