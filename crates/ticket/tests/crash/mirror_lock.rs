//! TCK-0136 cross-process mirror lock, through REAL child processes of the
//! binary (hermetic `common::World`s — empty env plus the world's `$HOME`,
//! `$TICKET_REGISTRY` and `$TICKET_EMBED_MODELS_DIR` before every
//! invocation, CWD in the world's project).
//!
//! Test-only hooks: `TICKET_TEST_HOLD_MIRROR_LOCK_MS` parks an `update`
//! while it holds the lock (right after its import pass), creating the file
//! `TICKET_TEST_HOLD_MIRROR_LOCK_PARKED` names once it is there, and
//! `TICKET_TEST_MIRROR_LOCK_NOTICE_MS` / `TICKET_TEST_SERVER_LOCK_WAIT_MS`
//! shorten the waiter's notice cadence and the server's bounded wait.
//!
//! | case | proves |
//! |------|--------|
//! | (a) | B waits behind A; both exit 0, B's write lands after A's |
//! | (b) | B prints `waiting for mirror lock held by pid <A> (…)`, exits 0 |
//! | (b′) | an API PATCH behind a held lock answers 409 `ok:false` `conflict`; reads are not blocked |
//! | (c) | A SIGKILLed while holding → the kernel frees the lock at once |
//! | (c′) | … also while a git child of A is still running |
//! | (d) | 8 concurrent updates of one ticket: no conflict warning, `sync` exit 0 |

use crate::common;

use common::serve::{ServeOpts, ServeProcess};

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use fs2::FileExt;
use serde_json::Value;

struct World {
    base: common::World,
    root: PathBuf,
    /// TCK-0128: the shared ticket's (random hash) id, captured at creation;
    /// `KITE-0001` in args is a placeholder for it.
    id: String,
}

fn world() -> World {
    let base = common::World::new();
    let root = base.dir("project").canonicalize().expect("canonical root");
    let w = World {
        base,
        root,
        id: String::new(),
    };
    let out = run(&w, &[], &["init", "KITE"], None);
    assert_eq!(out.status.code(), Some(0), "init failed:\n{}", both(&out));
    let out = run(&w, &[], &["task", "new", "Shared ticket"], None);
    assert_eq!(out.status.code(), Some(0), "new failed:\n{}", both(&out));
    let id = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .expect("the new id")
        .to_string();
    assert!(ticket::ids::is_hash_id("KITE", &id), "{id}");
    World { id, ..w }
}

fn command(w: &World, extra_env: &[(&str, &str)], args: &[&str]) -> Command {
    let mut command = w.base.ticket();
    command
        .current_dir(&w.root)
        .args(args.iter().map(|arg| arg.replace("KITE-0001", &w.id)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in extra_env {
        command.env(key, value);
    }
    command
}

fn spawn(w: &World, extra_env: &[(&str, &str)], args: &[&str], stdin: Option<&str>) -> Child {
    let mut child = command(w, extra_env, args).spawn().expect("spawn ticket");
    let mut pipe = child.stdin.take().expect("stdin pipe");
    if let Some(input) = stdin {
        pipe.write_all(input.as_bytes()).expect("write stdin");
    }
    drop(pipe);
    child
}

fn run(w: &World, extra_env: &[(&str, &str)], args: &[&str], stdin: Option<&str>) -> Output {
    spawn(w, extra_env, args, stdin)
        .wait_with_output()
        .expect("ticket finished")
}

fn both(out: &Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn lock_file(w: &World) -> PathBuf {
    w.root.join(".ticket/ticket.db-mirror.lock")
}

/// Poll until `path` exists.
fn wait_for_file(path: &Path, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !path.exists() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Spawn an `update` that parks for `hold_ms` while holding the lock, and
/// wait until it is there. The lock file naming the holder is not enough
/// (TCK-7msp): that is written right after acquiring, before the holder
/// runs `git config user.name` to find its actor. Killed in between, its
/// git child can still be short of its exec, with a copy of the lock's
/// descriptor — the lock then outlives the holder by a few milliseconds.
fn spawn_parked_holder(w: &World, hold_ms: &str, patch: &str) -> Child {
    let parked = w.base.root().join("holder-parked");
    let holder = spawn(
        w,
        &[
            ("TICKET_TEST_HOLD_MIRROR_LOCK_MS", hold_ms),
            (
                "TICKET_TEST_HOLD_MIRROR_LOCK_PARKED",
                parked.to_str().expect("utf8 path"),
            ),
        ],
        &["task", "KITE-0001", "update"],
        Some(patch),
    );
    let pid = holder.id();
    wait_for_file(&parked, &format!("pid {pid} never took the mirror lock"));
    let lines = std::fs::read_to_string(lock_file(w)).expect("read lock file");
    assert!(
        lines.starts_with(&format!("pid {pid}\n")),
        "pid {pid} holds the lock: {lines}"
    );
    holder
}

/// `true` when nobody holds the lock (a fresh descriptor can take it).
fn lock_is_free(w: &World) -> bool {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_file(w))
        .expect("open lock file");
    let free = file.try_lock_exclusive().is_ok();
    if free {
        let _ = FileExt::unlock(&file);
    }
    free
}

fn ticket_title(w: &World) -> String {
    let out = run(w, &[], &["--json", "task", "KITE-0001"], None);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let json: Value = serde_json::from_slice(&out.stdout).expect("json");
    json["data"]["ticket"]["title"]
        .as_str()
        .expect("title")
        .to_string()
}

#[test]
fn a_second_writer_waits_behind_the_holder_and_both_succeed() {
    let w = world();
    let a = spawn_parked_holder(&w, "800", r#"{"title":"Written by A"}"#);
    let started = Instant::now();
    let b = run(
        &w,
        &[],
        &["task", "KITE-0001", "update"],
        Some(r#"{"title":"Written by B"}"#),
    );
    let b_took = started.elapsed();
    let a = a.wait_with_output().expect("A finished");
    assert_eq!(a.status.code(), Some(0), "A: {}", both(&a));
    assert_eq!(b.status.code(), Some(0), "B: {}", both(&b));
    assert!(b_took >= Duration::from_millis(300), "B waited: {b_took:?}");
    for out in [&a, &b] {
        assert!(
            !String::from_utf8_lossy(&out.stderr).contains("conflict"),
            "{}",
            both(out)
        );
    }
    // B ran strictly after A: its title is the last write.
    assert_eq!(ticket_title(&w), "Written by B");
    assert!(lock_is_free(&w));
}

#[test]
fn a_waiting_writer_names_the_holder_every_notice_interval() {
    let w = world();
    // A long hold: under a loaded full-suite run B's process start alone can
    // eat most of a short one, leaving it fewer than two notice intervals.
    let a = spawn_parked_holder(&w, "4000", r#"{"status":"doing"}"#);
    let a_pid = a.id();
    let b = run(
        &w,
        &[("TICKET_TEST_MIRROR_LOCK_NOTICE_MS", "200")],
        &["task", "KITE-0001", "update"],
        Some(r#"{"title":"After the wait"}"#),
    );
    let a = a.wait_with_output().expect("A finished");
    assert_eq!(a.status.code(), Some(0), "A: {}", both(&a));
    assert_eq!(b.status.code(), Some(0), "B: {}", both(&b));
    let stderr = String::from_utf8_lossy(&b.stderr);
    let expected = format!(
        "waiting for mirror lock held by pid {a_pid} (ticket task {} update, since ",
        w.id
    );
    assert!(
        stderr
            .lines()
            .filter(|line| line.starts_with(&expected))
            .count()
            >= 2,
        "periodic notice naming A:\n{stderr}"
    );
    assert_eq!(ticket_title(&w), "After the wait");
}

#[test]
fn a_sigkilled_holder_frees_the_lock_immediately() {
    let w = world();
    let mut a = spawn_parked_holder(&w, "60000", r#"{"title":"Never lands"}"#);
    assert!(!lock_is_free(&w), "A holds the lock");
    a.kill().expect("SIGKILL A");
    a.wait().expect("reap A");
    assert!(lock_is_free(&w), "the kernel released A's flock");
    let started = Instant::now();
    let b = run(
        &w,
        &[],
        &["task", "KITE-0001", "update"],
        Some(r#"{"title":"B after the crash"}"#),
    );
    assert_eq!(b.status.code(), Some(0), "B: {}", both(&b));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "B never waited on a dead holder: {:?}",
        started.elapsed()
    );
    assert!(!String::from_utf8_lossy(&b.stderr).contains("waiting for mirror lock"));
    assert_eq!(ticket_title(&w), "B after the crash");
    let sync = run(&w, &[], &["sync"], None);
    assert_eq!(sync.status.code(), Some(0), "sync: {}", both(&sync));
}

/// The lock's descriptor is close-on-exec: a git child that outlives its
/// SIGKILLed holder does not keep the lock (TCK-7msp).
#[cfg(unix)]
#[test]
fn a_git_child_outliving_its_sigkilled_holder_does_not_keep_the_lock() {
    let w = world();
    // A `git` that says it runs, then stays until that file is gone (the
    // world dropping it included). Its own `sh` writes it: a descriptor of
    // ours open for writing, inherited by a sibling test's fork, would make
    // the exec fail with ETXTBSY on Linux.
    let bin = w.base.dir("bin");
    let running = w.base.root().join("git-running");
    let script = format!(
        "#!/bin/sh\n: > '{0}'\nwhile [ -e '{0}' ]; do sleep 0.05; done\n",
        running.display()
    );
    let mut writer = w
        .base
        .command("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod +x "$1""#, "sh"])
        .arg(bin.join("git"))
        .stdin(Stdio::piped())
        .spawn()
        .expect("spawn sh");
    let mut pipe = writer.stdin.take().expect("stdin pipe");
    pipe.write_all(script.as_bytes()).expect("write script");
    drop(pipe);
    assert!(writer.wait().expect("sh finished").success());

    let path = std::env::var("PATH").expect("PATH");
    let path = format!("{}:{path}", bin.display());
    // No hold hook: A waits on its git child, the lock held.
    let mut a = spawn(
        &w,
        &[("PATH", &path)],
        &["task", "KITE-0001", "update"],
        Some(r#"{"title":"Never lands"}"#),
    );
    wait_for_file(&running, "A never ran git");
    assert!(!lock_is_free(&w), "A holds the lock while git runs");
    a.kill().expect("SIGKILL A");
    a.wait().expect("reap A");
    assert!(lock_is_free(&w), "the running git child keeps A's flock");
    assert!(running.exists(), "git was still running");
}

#[test]
fn concurrent_updates_of_one_ticket_never_report_a_spurious_conflict() {
    let w = world();
    // A spec, or the move to todo warns about its absence (TCK-ma7j).
    let out = run(
        &w,
        &[],
        &["task", "KITE-0001", "spec", "set"],
        Some("# Spec\n\nDo it.\n"),
    );
    assert_eq!(out.status.code(), Some(0), "spec: {}", both(&out));
    let patches = [
        r#"{"status":"doing"}"#,
        r#"{"title":"Concurrent title one"}"#,
        r#"{"release":3}"#,
        r#"{"title":"Concurrent title two"}"#,
        r#"{"status":"todo"}"#,
        r#"{"title":"Concurrent title three"}"#,
        r#"{"release":null}"#,
        r#"{"title":"Concurrent title four"}"#,
    ];
    let children: Vec<Child> = patches
        .iter()
        .map(|patch| spawn(&w, &[], &["task", "KITE-0001", "update"], Some(patch)))
        .collect();
    for child in children {
        let out = child.wait_with_output().expect("update finished");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "update: {}", both(&out));
        assert!(
            !stderr.contains("conflict") && !stderr.contains("warning"),
            "no mirror conflict or warning: {stderr}"
        );
    }
    let sync = run(&w, &[], &["sync"], None);
    assert_eq!(sync.status.code(), Some(0), "sync: {}", both(&sync));
    let dirs: Vec<String> = std::fs::read_dir(w.root.join("docs/tasks"))
        .expect("task dir")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(&format!("{}-", w.id)))
        .collect();
    assert_eq!(dirs.len(), 1, "exactly one ticket directory: {dirs:?}");
}

// --- server: the bounded wait -------------------------------------------------------

/// `ticket serve` on the shared project with the server's mirror-lock
/// wait shortened to `wait_ms` (the test hook).
fn serve(w: &World, wait_ms: &str) -> ServeProcess {
    let spa = w.base.dir("spa");
    std::fs::write(spa.join("index.html"), "<html></html>").expect("spa index");
    let opts = ServeOpts::new("KITE").env("TICKET_TEST_SERVER_LOCK_WAIT_MS", wait_ms);
    ServeProcess::start(&w.base, &w.root, &spa, &opts)
}

/// One HTTP/1.1 request (Connection: close) → (status, JSON body).
fn http(port: u16, method: &str, path: &str, body: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("timeout");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .expect("write request");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read reply");
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("header terminator");
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let status: u16 = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("status code");
    let body = &raw[split + 4..];
    // Chunked replies: take the JSON object between the first `{` and the
    // last `}` (the bodies here are single small chunks).
    let start = body.iter().position(|b| *b == b'{').expect("json start");
    let end = body.iter().rposition(|b| *b == b'}').expect("json end");
    let json = serde_json::from_slice(&body[start..=end]).expect("json body");
    (status, json)
}

#[test]
fn an_api_write_behind_a_held_lock_answers_409_conflict_after_the_bounded_wait() {
    let w = world();
    let server = serve(&w, "300");

    // Hold the lock from this test process (another process, as far as
    // the server is concerned), with holder lines like a real holder's.
    let mut held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_file(&w))
        .expect("open lock");
    held.try_lock_exclusive().expect("test takes the lock");
    held.set_len(0).expect("truncate");
    write!(
        held,
        "pid 4242\ncommand ticket sync\nsince 2026-11-13T00:00:00Z\n"
    )
    .expect("holder lines");

    let started = Instant::now();
    let (status, json) = http(
        server.port,
        "PATCH",
        &format!("/api/projects/KITE/tasks/{}", w.id),
        r#"{"title":"From the API"}"#,
    );
    let took = started.elapsed();
    assert_eq!(status, 409, "{json}");
    assert_eq!(json["ok"], Value::Bool(false), "{json}");
    assert_eq!(json["error"]["code"], "conflict", "{json}");
    let message = json["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("held by pid 4242 (ticket sync, since 2026-11-13T00:00:00Z)"),
        "{message}"
    );
    assert_eq!(json["error"]["details"]["holder"]["pid"], 4242, "{json}");
    assert!(
        took >= Duration::from_millis(250),
        "bounded wait honored: {took:?}"
    );

    // Reads never take the lock.
    let (status, _) = http(
        server.port,
        "GET",
        &format!("/api/projects/KITE/tasks/{}", w.id),
        "",
    );
    assert_eq!(status, 200);

    FileExt::unlock(&held).expect("release");
    drop(held);
    let (status, json) = http(
        server.port,
        "PATCH",
        &format!("/api/projects/KITE/tasks/{}", w.id),
        r#"{"title":"From the API"}"#,
    );
    assert_eq!(status, 200, "{json}");
    assert_eq!(json["data"]["ticket"]["title"], "From the API", "{json}");
    drop(server);
    assert_eq!(ticket_title(&w), "From the API");
}
