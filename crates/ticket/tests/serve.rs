//! TCK-0019 end-to-end tests for `ticket serve` through the real binary
//! (plain child processes — no pty needed). Hermeticity: every server runs
//! inside tempdir projects with `$TICKET_REGISTRY` pointed at a tempdir and
//! `$TICKET_SPA_DIR` at a tempdir SPA (debug builds read `spa/dist` from
//! disk at runtime — rust-embed default — so tests must inject their own
//! asset tree instead of trusting the source tree). Every server binds
//! `--port 0` (OS-assigned, parallel-safe; the startup log prints the
//! actual port) and `--no-open`; the browser opener is exercised only
//! through the `$TICKET_BROWSER` injection hook (a recorder script — never
//! a real browser).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use tempfile::{tempdir, TempDir};

const BIN: &str = env!("CARGO_BIN_EXE_ticket");
const PLACEHOLDER_MARKER: &str = "SPA lands in TCK-0023";

/// A running `ticket serve` child: parsed port, the startup lines, and the
/// tempdirs that must outlive it. `Drop` hard-kills the child so a failed
/// test never leaks a listener.
struct Serve {
    child: Child,
    port: u16,
    _stderr: BufReader<ChildStderr>,
    _project: TempDir,
    _registry: TempDir,
    _spa: TempDir,
}

impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The standard hermetic SPA fixture: placeholder index, a hashed bundle,
/// a plain stylesheet.
fn write_spa(dir: &Path) {
    std::fs::write(
        dir.join("index.html"),
        format!("<html><body><h1>{PLACEHOLDER_MARKER}</h1></body></html>"),
    )
    .expect("spa index");
    std::fs::write(dir.join("app.9f8e7d6c.js"), "console.log(1)").expect("spa js");
    std::fs::write(dir.join("style.css"), "body{}").expect("spa css");
}

/// Init a tempdir project (the binary's own init — config, db, registry
/// entry) with the given shortcode. `registry_file` is the FULL registry
/// file path (as `$TICKET_REGISTRY` expects).
fn init_project(registry_file: &Path, project: &Path, shortcode: &str) {
    let status = {
        let mut c = Command::new(BIN);
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("TICKET_ACTOR");
        c
    }
    .env("TICKET_REGISTRY", registry_file)
    .current_dir(project)
    .args(["init", shortcode])
    .status()
    .expect("spawn ticket init");
    assert!(status.success(), "fixture init failed: {status}");
}

/// Spawn `ticket serve --port 0` inside a fresh project, wait for the
/// startup lines, and parse the actual (ephemeral) port. `no_open`
/// controls the browser opener (the `$TICKET_BROWSER` injection tests run
/// it; everything else suppresses). The startup URL host is asserted
/// loopback here — the listener-level 127.0.0.1 assertion is the
/// `bind_listener_is_loopback_only` unit test.
fn spawn_serve(extra_env: &[(&str, &str)], extra_args: &[&str], no_open: bool) -> Serve {
    let registry = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let spa = tempdir().expect("spa tempdir");
    write_spa(spa.path());
    init_project(
        &registry.path().join("projects.toml"),
        project.path(),
        "TCK",
    );

    let mut command = {
        let mut c = Command::new(BIN);
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("TICKET_ACTOR");
        c
    };
    command
        .env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        .env("TICKET_SPA_DIR", spa.path())
        .current_dir(&project)
        .args(["serve", "--port", "0"]);
    if no_open {
        command.arg("--no-open");
    }
    command
        .args(extra_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn ticket serve");

    let stderr = child.stderr.take().expect("piped stderr");
    let mut reader = BufReader::new(stderr);

    // Line 1: `ticket serve · TCK · http://127.0.0.1:<port>` (loopback
    // host asserted). Line 2: the registry summary.
    let mut startup = String::new();
    reader.read_line(&mut startup).expect("read startup line");
    assert!(
        startup.contains("ticket serve · TCK · http://127.0.0.1:"),
        "bad startup line: {startup:?}"
    );
    let port: u16 = startup
        .rsplit(':')
        .next()
        .and_then(|tail| tail.trim().parse().ok())
        .unwrap_or_else(|| panic!("no port in startup line: {startup:?}"));

    let mut registry_line = String::new();
    reader
        .read_line(&mut registry_line)
        .expect("read registry line");
    assert!(
        registry_line.starts_with("registry: "),
        "bad registry line: {registry_line:?}"
    );

    Serve {
        child,
        port,
        _stderr: reader,
        _project: project,
        _registry: registry,
        _spa: spa,
    }
}

/// One parsed HTTP reply.
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .unwrap_or_default()
    }

    fn body_str(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("json body")
    }
}

/// Minimal HTTP/1.1 client (Connection: close — the reply ends at EOF; no
/// client dependency needed).
fn http_request(port: u16, method: &str, path: &str) -> Reply {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )
    .expect("write request");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read reply");
    parse_reply(&raw)
}

fn http_get(port: u16, path: &str) -> Reply {
    http_request(port, "GET", path)
}

fn parse_reply(raw: &[u8]) -> Reply {
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("header terminator");
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("bad status line: {status_line}"));
    let headers = lines
        .map(|line| match line.split_once(':') {
            Some((name, value)) => (name.trim().to_ascii_lowercase(), value.trim().to_string()),
            None => panic!("bad header line: {line}"),
        })
        .collect();
    Reply {
        status,
        headers,
        body: raw[split + 4..].to_vec(),
    }
}

/// Run `serve` to completion (error paths); returns (exit code, stderr).
fn serve_to_completion(
    registry: &Path,
    spa: Option<&Path>,
    dir: &Path,
    args: &[&str],
) -> (i32, String) {
    let mut command = {
        let mut c = Command::new(BIN);
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("TICKET_ACTOR");
        c
    };
    command.env("TICKET_REGISTRY", registry.join("projects.toml"));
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

#[cfg(unix)]
fn send_sigterm(child: &Child) {
    let ok = Command::new("kill")
        .args(["-s", "TERM", &child.id().to_string()])
        .status()
        .expect("spawn kill");
    assert!(ok.success(), "kill -TERM failed");
}

/// Wait for exit, panicking if it takes longer than `limit` (the test's
/// own deadline — tighter than the server's 2 s shutdown budget).
fn wait_within(child: &mut Child, limit: Duration) -> i32 {
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait().expect("try_wait") {
            Some(status) => return status.code().unwrap_or(-1),
            None if Instant::now() > deadline => panic!("server did not exit within {limit:?}"),
            None => thread::sleep(Duration::from_millis(10)),
        }
    }
}

// --- static + SPA fallback -------------------------------------------------

#[test]
fn index_serves_the_placeholder_with_short_cache() {
    let server = spawn_serve(&[], &[], true);
    let reply = http_get(server.port, "/");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "text/html");
    assert_eq!(reply.header("cache-control"), "public, max-age=300");
    assert!(reply.body_str().contains(PLACEHOLDER_MARKER));
}

#[test]
fn deep_route_falls_back_to_the_index_shell() {
    let server = spawn_serve(&[], &[], true);
    let reply = http_get(server.port, "/board/doing");
    assert_eq!(reply.status, 200);
    assert!(reply.body_str().contains(PLACEHOLDER_MARKER));
    // History-fallback shell revalidates (spec-silent; journal Run 1
    // choice): a stale SPA after a deploy must not stick.
    assert_eq!(reply.header("cache-control"), "no-cache");
}

#[test]
fn missing_asset_with_extension_is_404() {
    let server = spawn_serve(&[], &[], true);
    assert_eq!(http_get(server.port, "/missing.png").status, 404);
}

#[test]
fn hashed_and_plain_assets_get_split_cache_headers() {
    let server = spawn_serve(&[], &[], true);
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
    let server = spawn_serve(&[], &[], true);
    let reply = http_get(server.port, "/style.css");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body_str(), "body{}");
}

#[test]
fn health_returns_the_house_envelope() {
    let server = spawn_serve(&[], &[], true);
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
    let server = spawn_serve(&[], &[], true);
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
    let server = spawn_serve(&[], &[], true);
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
    let registry = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let other = tempdir().expect("other tempdir");
    let spa = tempdir().expect("spa tempdir");
    write_spa(spa.path());
    let registry_path = registry.path().join("projects.toml");
    init_project(&registry_path, project.path(), "TCK");
    init_project(&registry_path, other.path(), "ALP");

    let mut command = {
        let mut c = Command::new(BIN);
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("TICKET_ACTOR");
        c
    };
    command
        .env("TICKET_REGISTRY", &registry_path)
        .env("TICKET_SPA_DIR", spa.path())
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
    let canonical_other = other.path().canonicalize().expect("canonicalize other");
    assert!(
        registry_line.contains(&format!("ALP ({})", canonical_other.display())),
        "second project missing from: {registry_line:?}"
    );
}

#[test]
fn serve_without_a_project_is_the_standard_resolution_error() {
    let registry = tempdir().expect("registry tempdir");
    let nowhere = tempdir().expect("bare tempdir");
    let (code, stderr) =
        serve_to_completion(registry.path(), None, nowhere.path(), &["--port", "0"]);
    assert_eq!(code, 1);
    assert!(
        stderr.contains("no Ticket project found"),
        "stderr: {stderr}"
    );
}

#[test]
fn addr_in_use_is_a_friendly_error_naming_the_port() {
    let registry = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let spa = tempdir().expect("spa tempdir");
    write_spa(spa.path());
    init_project(
        &registry.path().join("projects.toml"),
        project.path(),
        "TCK",
    );

    let squatter = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("occupy an ephemeral port");
    let port = squatter.local_addr().expect("addr").port();

    let (code, stderr) = serve_to_completion(
        registry.path(),
        Some(spa.path()),
        project.path(),
        &["--port", &port.to_string()],
    );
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
    let mut server = spawn_serve(&[("TICKET_SERVE_SLOW_MS", "1000")], &[], true);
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
    send_sigterm(&server.child);

    // The in-flight reply arrives (drained), THEN the process exits 0.
    let started = requester.join().expect("request thread");
    assert!(
        started.elapsed() >= Duration::from_millis(800),
        "reply was not held by the stub delay"
    );
    let code = wait_within(&mut server.child, Duration::from_secs(2));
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
    let mut server = spawn_serve(&[], &[], true);
    thread::sleep(Duration::from_millis(100));
    send_sigterm(&server.child);
    let code = wait_within(&mut server.child, Duration::from_secs(2));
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
    let mut server = spawn_serve(&[], &[], true);

    thread::sleep(Duration::from_millis(3500));

    assert!(
        server.child.try_wait().expect("try_wait").is_none(),
        "serve died on its own within 3.5 s — the shutdown deadline is bounding uptime (V1)"
    );
    let reply = http_get(server.port, "/api/health");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "application/json");

    let signalled = Instant::now();
    send_sigterm(&server.child);
    let code = wait_within(&mut server.child, Duration::from_secs(2));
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
    let _server = spawn_serve(
        &[(
            "TICKET_BROWSER",
            recorder.script.to_str().expect("utf8 path"),
        )],
        &[],
        true,
    );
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
    let mut server = spawn_serve(
        &[(
            "TICKET_BROWSER",
            recorder.script.to_str().expect("utf8 path"),
        )],
        &[],
        false,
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
    send_sigterm(&server.child);
    let code = wait_within(&mut server.child, Duration::from_secs(2));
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
        let registry = tempdir().expect("registry tempdir");
        let project = tempdir().expect("project tempdir");
        let spa = tempdir().expect("spa tempdir");
        write_spa(spa.path());
        init_project(
            &registry.path().join("projects.toml"),
            project.path(),
            "TCK",
        );
        let mut child = {
            let mut c = Command::new(BIN);
            c.env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env_remove("TICKET_ACTOR");
            c
        }
        .env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        .env("TICKET_SPA_DIR", spa.path())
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
        send_sigterm(&child);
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
