//! TCK-0021 end-to-end tests for the SSE change feed (`GET /api/projects/TCK/events`)
//! through the real server binary, with a recorder SSE client over a
//! plain socket (no EventSource, no pty — the journal's note). Hermetic:
//! tempdir projects, injected `$TICKET_REGISTRY` + `$TICKET_SPA_DIR`,
//! `--port 0`, `--no-open`; timing assertions use generous margins (the
//! CI-safety rule).
//!
//! The client speaks real HTTP/1.1 and decodes chunked transfer (the
//! streaming body's only HTTP/1.1 encoding), so what these tests pin is
//! the wire contract an `EventSource` actually sees: `hello`, identity
//! events for API (direct) and CLI-subprocess (watcher-synthetic)
//! writes — including comment/question MUTATIONS (the per-ticket child
//! fingerprints) — per-ticket ordering, `Last-Event-ID` replay (and its
//! honest gaps: underflow, a future id, a restart reset), heartbeat
//! comments, idle silence, and clean stream drops on SIGTERM.
//!
//! One deliberate omission (documented in the module docs of
//! `src/server/events.rs`): forcing a REAL broadcast lag over loopback
//! would need more unread events than the kernel socket buffers absorb;
//! the `ev: gap` mapping is unit-tested instead.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};

use common::api::Reply;
use common::ids::Ids;

// TCK-0128: ids are random hash ids. Each test (its own thread) keeps the
// legacy-looking ids it always wrote as PLACEHOLDERS (`TCK-0001` = the
// first ticket created in TCK, …): the wrappers below translate every
// request path/body and CLI argv/stdin, and learn each created id.
thread_local! {
    static IDS: Ids = Ids::new();
}

/// Placeholders → real ids.
fn r(text: &str) -> String {
    IDS.with(|ids| ids.real(text))
}

/// `ids` sorted — the order of a sorted list of real ids.
fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

/// [`common::api::request`] with placeholder translation; a successful
/// `POST /api/projects/TCK/tasks` learns the created id.
fn request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Reply {
    let body = body.map(r);
    let reply = common::api::request(port, method, &r(path), headers, body.as_deref());
    if method == "POST"
        && path.split('?').next() == Some("/api/projects/TCK/tasks")
        && reply.status == 200
    {
        if let Some(id) = reply.json()["data"]["ticket"]["id"].as_str() {
            IDS.with(|ids| {
                ids.learn(id);
            });
        }
    }
    // TCK-0131: comment/question ids are random — learn them on add.
    let path_only = path.split('?').next().unwrap_or(path);
    if method == "POST"
        && (path_only.ends_with("/comments") || path_only.ends_with("/questions"))
        && reply.status == 200
    {
        IDS.with(|ids| ids.learn_new_ids(&reply.body_str()));
    }
    reply
}

/// [`common::api::run_cli`] with placeholder translation; a successful
/// `task new` learns the created id.
fn run_cli<I, S>(registry: &Path, cwd: &Path, args: I, stdin: Option<&str>) -> std::process::Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args.into_iter().map(|arg| r(arg.as_ref())).collect();
    let stdin = stdin.map(r);
    let out = common::api::run_cli(registry, cwd, &args, stdin.as_deref());
    let creates = args
        .windows(2)
        .any(|pair| pair[0] == "task" && pair[1] == "new");
    if creates && out.status.success() {
        IDS.with(|ids| {
            ids.learn_output(&String::from_utf8_lossy(&out.stdout));
        });
    }
    let adds = args
        .windows(2)
        .any(|pair| (pair[0] == "comment" || pair[0] == "question") && pair[1] == "add");
    if adds && out.status.success() {
        IDS.with(|ids| ids.learn_new_ids(&String::from_utf8_lossy(&out.stdout)));
    }
    out
}

const BIN: &str = env!("CARGO_BIN_EXE_ticket");

// --- hermetic server fixture -----------------------------------------------------

/// A running `ticket serve` with env control for the SSE test hooks.
struct SseServer {
    child: Child,
    port: u16,
    root: PathBuf,
    registry_file: PathBuf,
    /// A second registered project's root, for the multi-project test.
    alp_root: Option<PathBuf>,
    _stderr: BufReader<ChildStderr>,
    _project: TempDir,
    _registry: TempDir,
    _spa: TempDir,
}

impl Drop for SseServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Spawn `ticket serve` on a fresh registered project. `extra_env`
/// carries the test hooks (`$TICKET_SSE_HEARTBEAT_MS`).
fn spawn_server(extra_env: &[(&str, &str)]) -> SseServer {
    let registry = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let spa = tempdir().expect("spa tempdir");
    std::fs::write(spa.path().join("index.html"), "<html>spa</html>").expect("spa index");
    let registry_file = registry.path().join("projects.toml");
    let init = run_cli(&registry_file, project.path(), ["init", "TCK"], None);
    assert_eq!(
        init.status.code(),
        Some(0),
        "init failed: {}",
        String::from_utf8_lossy(&init.stderr)
    );

    let mut command = {
        let mut c = Command::new(BIN);
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("TICKET_ACTOR");
        c
    };
    command
        .env("TICKET_REGISTRY", &registry_file)
        .env("TICKET_SPA_DIR", spa.path())
        .current_dir(&project)
        .args(["serve", "--port", "0", "--no-open"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn ticket serve");
    let stderr = child.stderr.take().expect("piped stderr");
    let mut reader = BufReader::new(stderr);
    let mut startup = String::new();
    reader.read_line(&mut startup).expect("startup line");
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
    reader.read_line(&mut registry_line).expect("registry line");
    assert!(registry_line.starts_with("registry: "));

    SseServer {
        child,
        port,
        root: project.path().to_path_buf(),
        registry_file,
        alp_root: None,
        _stderr: reader,
        _project: project,
        _registry: registry,
        _spa: spa,
    }
}

/// One CLI command in the served project (subprocess — the
/// cross-process write source).
fn cli(server: &SseServer, args: &[&str], stdin: Option<&str>) {
    let output = run_cli(&server.registry_file, &server.root, args, stdin);
    assert_eq!(
        output.status.code(),
        Some(0),
        "cli {args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

/// One API write through the served project's HTTP surface.
fn api(server: &SseServer, method: &str, path: &str, body: Value) -> Reply {
    let reply = request(
        server.port,
        method,
        path,
        &[("content-type", "application/json")],
        Some(&body.to_string()),
    );
    assert!(
        reply.status == 200 || reply.status == 409,
        "{method} {path} -> {} : {}",
        reply.status,
        reply.body_str()
    );
    reply
}

/// Seed one ticket (`TCK-0001`) with a desc line, one comment
/// (`c-000001`) and one two-suggestion question (`q-000001`) via CLI
/// subprocess writes — the agent-in-terminal Q&A substrate the child
/// mutation tests mutate afterwards.
fn seed_child_rows(server: &SseServer) -> String {
    cli(server, &["task", "new", "Q&A flow"], None);
    cli(
        server,
        &["task", &r("TCK-0001"), "desc", "set"],
        Some("hello line\n"),
    );
    cli(
        server,
        &[
            "task",
            &r("TCK-0001"),
            "comment",
            "add",
            "--target",
            "desc",
            "--from",
            "L1-C1",
            "--to",
            "L1-C5",
        ],
        Some("original note"),
    );
    cli(
        server,
        &["task", &r("TCK-0001"), "question", "add"],
        Some(r#"{"question":"ship it?","suggestions":[{"text":"yes"},{"text":"no"}]}"#),
    );
    r("TCK-0001")
}

/// Wait for one per-ticket synthetic child event (the fingerprint
/// aggregates carry the ticket, never a row id) and assert the ≤1 s
/// budget — the watcher's 250 ms cadence plus the commit↦emit grace.
fn expect_child_event(
    client: &mut SseClient,
    event: &str,
    kind: &str,
    ticket: &str,
    started: Instant,
) {
    let frame = client
        .next_named(event, Duration::from_secs(2))
        .unwrap_or_else(|| panic!("no {event} event for kind {kind:?}"));
    let data = frame.data_json();
    assert_eq!(data["kind"], kind, "{event} payload: {data}");
    assert_eq!(data["ticket"], ticket, "{event} payload: {data}");
    assert!(
        data.get("id").is_none(),
        "per-ticket synthetics carry no row id: {data}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{event} {kind} took {:?} to surface",
        started.elapsed()
    );
}

// --- the restart fixture ------------------------------------------------------------

/// One `ticket serve` generation over EXISTING registry/project/SPA
/// dirs (the restart test's second process gets a fresh event hub:
/// empty ring, persistent `counters`).
struct ServeGeneration {
    child: Child,
    port: u16,
    _stderr: BufReader<ChildStderr>,
}

impl Drop for ServeGeneration {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_generation(registry_file: &Path, root: &Path, spa: &Path) -> ServeGeneration {
    let mut command = {
        let mut c = Command::new(BIN);
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("TICKET_ACTOR");
        c
    };
    command
        .env("TICKET_REGISTRY", registry_file)
        .env("TICKET_SPA_DIR", spa)
        .current_dir(root)
        .args(["serve", "--port", "0", "--no-open"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn ticket serve");
    let stderr = child.stderr.take().expect("piped stderr");
    let mut reader = BufReader::new(stderr);
    let mut startup = String::new();
    reader.read_line(&mut startup).expect("startup line");
    assert!(
        startup.contains("ticket serve · TCK · http://127.0.0.1:"),
        "bad startup line: {startup:?}"
    );
    let port: u16 = startup
        .rsplit(':')
        .next()
        .and_then(|tail| tail.trim().parse().ok())
        .unwrap_or_else(|| panic!("no port in startup line: {startup:?}"));
    ServeGeneration {
        child,
        port,
        _stderr: reader,
    }
}

// --- the recorder SSE client ------------------------------------------------------

/// One parsed SSE frame (`id:`/`event:`/`data:` lines + comments).
#[derive(Debug, Clone)]
struct Frame {
    id: Option<u64>,
    event: Option<String>,
    data: Option<String>,
    comment: bool,
}

impl Frame {
    fn data_json(&self) -> Value {
        serde_json::from_str(self.data.as_deref().expect("data line")).expect("frame data json")
    }
}

/// One phase of incremental chunked decoding.
#[derive(PartialEq)]
enum ChunkPhase {
    /// Expecting a `<hex-size>\r\n` header line.
    Header,
    /// Inside chunk data (`chunk_remaining` bytes left).
    Data,
    /// Expecting the chunk's trailing CRLF.
    Crlf,
}

/// A plain-socket SSE reader: real HTTP/1.1, incremental chunked
/// decoding, frame splitting on blank lines — the EventSource view of
/// the endpoint without a browser.
struct SseClient {
    reader: BufReader<TcpStream>,
    stream: TcpStream,
    chunked: bool,
    phase: ChunkPhase,
    /// Raw (still framed) bytes read off the socket.
    raw: Vec<u8>,
    /// Decode cursor into `raw`.
    cursor: usize,
    /// Bytes remaining in the current chunk.
    chunk_remaining: usize,
    /// Decoded body bytes not yet split into frames.
    pending: Vec<u8>,
    eof: bool,
    status: u16,
    headers: Vec<(String, String)>,
}

impl SseClient {
    fn connect(port: u16, extra_headers: &[(&str, &str)]) -> SseClient {
        SseClient::connect_to(port, "TCK", extra_headers)
    }

    /// [`SseClient::connect`] on project `code`'s feed
    /// (`/api/projects/{code}/events`, TCK-nmah).
    fn connect_to(port: u16, code: &str, extra_headers: &[(&str, &str)]) -> SseClient {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("read timeout");
        let mut writer = stream.try_clone().expect("clone for writing");
        let mut request =
            format!("GET /api/projects/{code}/events HTTP/1.1\r\nHost: 127.0.0.1\r\n");
        for (name, value) in extra_headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str("\r\n");
        writer.write_all(request.as_bytes()).expect("write request");
        let reader = BufReader::new(stream);

        let mut client = SseClient {
            reader,
            stream: writer,
            chunked: false,
            phase: ChunkPhase::Header,
            raw: Vec::new(),
            cursor: 0,
            chunk_remaining: 0,
            pending: Vec::new(),
            eof: false,
            status: 0,
            headers: Vec::new(),
        };
        client.read_head();
        client
    }

    /// Read the response head (through the blank line), leaving body
    /// bytes in `raw`.
    fn read_head(&mut self) {
        loop {
            let mut line = String::new();
            self.reader.read_line(&mut line).expect("head line");
            if line == "\r\n" || line.is_empty() {
                break;
            }
            if self.status == 0 {
                self.status = line
                    .split(' ')
                    .nth(1)
                    .and_then(|code| code.parse().ok())
                    .unwrap_or_else(|| panic!("bad status line: {line:?}"));
            } else if let Some((name, value)) = line.split_once(':') {
                self.headers
                    .push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
            }
        }
        self.chunked = self
            .headers
            .iter()
            .any(|(name, value)| name == "transfer-encoding" && value.contains("chunked"));
        // Pull whatever body bytes arrived with the head.
        self.pull_raw(Instant::now() + Duration::from_millis(2000));
    }

    fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .unwrap_or_default()
    }

    /// Read more socket bytes into `raw` (false on timeout or EOF).
    fn pull_raw(&mut self, deadline: Instant) -> bool {
        if self.eof {
            return false;
        }
        let wait = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or(Duration::from_millis(1));
        let _ = self.stream.set_read_timeout(Some(wait));
        let mut buffer = [0u8; 8192];
        match self.reader.read(&mut buffer) {
            Ok(0) => {
                self.eof = true;
                false
            }
            Ok(count) => {
                self.raw.extend_from_slice(&buffer[..count]);
                true
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                false
            }
            Err(err) => panic!("sse socket read: {err}"),
        }
    }

    /// Move raw chunked/plain bytes into `pending`.
    fn decode_available(&mut self) {
        if !self.chunked {
            self.pending.extend_from_slice(&self.raw[self.cursor..]);
            self.cursor = self.raw.len();
            return;
        }
        loop {
            match self.phase {
                ChunkPhase::Header => {
                    let Some(newline) = self.raw[self.cursor..]
                        .iter()
                        .position(|byte| *byte == b'\n')
                    else {
                        return;
                    };
                    let line_end = self.cursor + newline;
                    let header = String::from_utf8_lossy(&self.raw[self.cursor..line_end])
                        .trim()
                        .to_string();
                    self.cursor = line_end + 1;
                    let size_text = header.split(';').next().unwrap_or("").trim().to_string();
                    let size = usize::from_str_radix(&size_text, 16).unwrap_or(0);
                    if size == 0 {
                        self.eof = true; // terminal chunk: the body is done
                        return;
                    }
                    self.chunk_remaining = size;
                    self.phase = ChunkPhase::Data;
                }
                ChunkPhase::Data => {
                    let available = self.raw.len() - self.cursor;
                    if available == 0 {
                        return;
                    }
                    let take = available.min(self.chunk_remaining);
                    let range = self.cursor..self.cursor + take;
                    self.pending.extend_from_slice(&self.raw[range]);
                    self.cursor += take;
                    self.chunk_remaining -= take;
                    if self.chunk_remaining == 0 {
                        // The chunk's trailing CRLF has its own phase: a
                        // read boundary between data and CRLF must never
                        // be misread as an empty (terminal) size line.
                        self.phase = ChunkPhase::Crlf;
                    }
                }
                ChunkPhase::Crlf => {
                    if self.raw.len() < self.cursor + 2 {
                        return;
                    }
                    self.cursor += 2;
                    self.phase = ChunkPhase::Header;
                }
            }
        }
    }

    /// The next complete frame, or `None` on timeout / a stream that
    /// ended with nothing pending.
    fn next_frame(&mut self, timeout: Duration) -> Option<Frame> {
        let deadline = Instant::now() + timeout;
        loop {
            self.decode_available();
            if let Some(index) = find_frame_end(&self.pending) {
                let frame_bytes: Vec<u8> = self.pending.drain(..index + 2).collect();
                return Some(parse_frame(&frame_bytes));
            }
            if self.eof && self.pending.is_empty() {
                return None;
            }
            if !self.pull_raw(deadline) {
                self.decode_available();
                if let Some(index) = find_frame_end(&self.pending) {
                    let frame_bytes: Vec<u8> = self.pending.drain(..index + 2).collect();
                    return Some(parse_frame(&frame_bytes));
                }
                return None; // timed out (or EOF with no complete frame)
            }
        }
    }

    /// Whether the stream ends (EOF) within `timeout` — the shutdown
    /// contract: the connection drops, it does not hang.
    fn ends_within(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.eof {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            self.pull_raw(deadline);
        }
    }

    /// Wait for the next frame whose `event:` equals `name`.
    fn next_named(&mut self, name: &str, timeout: Duration) -> Option<Frame> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or(Duration::from_millis(1));
            match self.next_frame(remaining) {
                Some(frame) if frame.event.as_deref() == Some(name) => return Some(frame),
                Some(_other) => continue,
                None => return None,
            }
        }
    }
}

/// The blank line ending one frame (axum writes `\n` line endings; a
/// defensive `\r\n\r\n` match is included).
fn find_frame_end(pending: &[u8]) -> Option<usize> {
    pending
        .windows(2)
        .position(|window| window == b"\n\n")
        .or_else(|| pending.windows(4).position(|window| window == b"\r\n\r\n"))
}

fn parse_frame(bytes: &[u8]) -> Frame {
    let text = String::from_utf8_lossy(bytes);
    let mut frame = Frame {
        id: None,
        event: None,
        data: None,
        comment: false,
    };
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.starts_with(':') {
            frame.comment = true;
        } else if let Some(value) = line.strip_prefix("id: ") {
            frame.id = value.trim().parse().ok();
        } else if let Some(value) = line.strip_prefix("event: ") {
            frame.event = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("data: ") {
            frame.data = Some(value.trim().to_string());
        }
    }
    frame
}

#[cfg(unix)]
fn send_sigterm(child: &Child) {
    let ok = Command::new("kill")
        .args(["-s", "TERM", &child.id().to_string()])
        .status()
        .expect("spawn kill");
    assert!(ok.success(), "kill -TERM failed");
}

#[cfg(unix)]
fn wait_within(child: &mut Child, limit: Duration) -> i32 {
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait().expect("try_wait") {
            Some(status) => return status.code().unwrap_or(-1),
            None if Instant::now() > deadline => panic!("server did not exit within {limit:?}"),
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

// --- tests -------------------------------------------------------------------------

/// The endpoint's headers, the hello contract (snapshot tag + SPA
/// fallback), and identity events for API writes — including the
/// comment/question dedupe (no redundant synthetic `task updated` for
/// the same write) and the 405 on non-GET.
#[test]
fn hello_contract_and_api_write_events() {
    let server = spawn_server(&[]);
    let mut client = SseClient::connect(server.port, &[]);

    assert_eq!(client.status, 200);
    assert!(
        client
            .header("content-type")
            .starts_with("text/event-stream"),
        "content-type: {}",
        client.header("content-type")
    );
    assert_eq!(client.header("cache-control"), "no-cache");

    let hello = client
        .next_frame(Duration::from_secs(2))
        .expect("hello frame");
    assert_eq!(hello.event.as_deref(), Some("hello"));
    let data = hello.data_json();
    assert_eq!(data["type"], "hello");
    assert_eq!(data["project"], "TCK");
    assert!(data["snapshot"].is_null(), "empty project: {data}");
    assert_eq!(data["fallback"]["poll_ms"], 10_000, "{data}");
    assert!(hello.id.is_some(), "hello carries the resume id");

    // A create, a metadata update, a content write.
    let created = api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "SSE one", "status": "todo"}),
    );
    let id = created.json()["data"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    let frame = client
        .next_named("task", Duration::from_secs(2))
        .expect("task created event");
    let data = frame.data_json();
    assert_eq!(data["type"], "task");
    assert_eq!(data["kind"], "created");
    assert_eq!(data["id"], id.as_str());
    assert!(data["rev"].is_string());
    assert!(frame.id.is_some(), "identity events carry id:");

    api(
        &server,
        "PATCH",
        &format!("/api/projects/TCK/tasks/{id}"),
        json!({"title": "SSE one renamed"}),
    );
    let frame = client
        .next_named("task", Duration::from_secs(2))
        .expect("task updated event");
    assert_eq!(frame.data_json()["kind"], "updated");

    api(
        &server,
        "PUT",
        &format!("/api/projects/TCK/tasks/{id}/desc"),
        json!({"content": "line one\n"}),
    );
    let frame = client
        .next_named("task", Duration::from_secs(2))
        .expect("task updated event after content write");
    assert_eq!(frame.data_json()["kind"], "updated");

    // A comment on that content: the direct comment event, and NO
    // follow-up synthetic task event for the same write (the revision
    // pair covers the modified_at bump) — the quiet window proves it.
    api(
        &server,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/comments"),
        json!({"target": "desc", "from": "L1-C1", "to": "L1-C5", "text": "note"}),
    );
    let frame = client
        .next_named("comment", Duration::from_secs(2))
        .expect("comment created event");
    let data = frame.data_json();
    assert_eq!(data["kind"], "created");
    assert_eq!(data["ticket"], id.as_str());
    assert_eq!(data["id"], r("c-000001"));
    assert!(
        client.next_frame(Duration::from_millis(800)).is_none(),
        "no synthetic task event may follow an in-process comment"
    );

    // A question: the direct event only, same reasoning.
    api(
        &server,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/questions"),
        json!({"question": "ship it?", "suggestions": [{"text": "yes"}]}),
    );
    let frame = client
        .next_named("question", Duration::from_secs(2))
        .expect("question created event");
    assert_eq!(frame.data_json()["kind"], "created");
    assert_eq!(frame.data_json()["id"], r("q-000001"));
    assert!(
        client.next_frame(Duration::from_millis(800)).is_none(),
        "no synthetic task event may follow an in-process question"
    );

    // Themes and links carry identity too.
    api(
        &server,
        "POST",
        "/api/projects/TCK/themes",
        json!({"name": "SSE Feature"}),
    );
    let frame = client
        .next_named("theme", Duration::from_secs(2))
        .expect("theme created event");
    assert_eq!(frame.data_json()["id"], "sse-feature");

    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "SSE two"}),
    );
    let other = &r("TCK-0002");
    let _ = client.next_named("task", Duration::from_secs(2));
    api(
        &server,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/links"),
        json!({"kind": "related", "other": other}),
    );
    let mut linked = Vec::new();
    while linked.len() < 2 {
        let frame = client
            .next_named("link", Duration::from_secs(2))
            .expect("link events for both endpoints");
        linked.push(
            frame.data_json()["ticket"]
                .as_str()
                .expect("ticket")
                .to_string(),
        );
    }
    linked.sort();
    assert_eq!(linked, sorted(vec![id.clone(), other.to_string()]));

    // Non-GET on the events route: the house 405 envelope.
    let reply = request(
        server.port,
        "POST",
        "/api/projects/TCK/events",
        &[],
        Some("{}"),
    );
    assert_eq!(reply.status, 405);
    assert_eq!(reply.json()["error"]["code"], "method-not-allowed");
}

/// Cross-process writes surface within the budget: each CLI write is
/// detected by the 250 ms watcher (acceptance: ~300 ms; asserted well
/// under 1 s), including the soft-delete path (`deleted_at`, not
/// `modified_at`).
#[test]
fn cli_subprocess_writes_surface_quickly() {
    let server = spawn_server(&[]);
    cli(&server, &["task", "new", "CLI one"], None);

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    let started = Instant::now();
    cli(&server, &["task", "new", "CLI two"], None);
    let frame = client
        .next_named("task", Duration::from_secs(2))
        .expect("synthetic created event");
    assert_eq!(frame.data_json()["kind"], "created");
    assert_eq!(frame.data_json()["id"], json!(r("TCK-0002")));
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "external write took {elapsed:?} to surface"
    );

    let started = Instant::now();
    cli(&server, &["task", &r("TCK-0001"), "move", "doing"], None);
    let frame = client
        .next_named("task", Duration::from_secs(2))
        .expect("synthetic updated event");
    assert_eq!(frame.data_json()["kind"], "updated");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "external move took {:?} to surface",
        started.elapsed()
    );

    // An external comment: the rowid sweep announces the comment (the
    // ticket row's revision did not move — comment ops bump only
    // modified_at — so there is no task event to expect).
    cli(
        &server,
        &["task", &r("TCK-0001"), "desc", "set"],
        Some("hello line\n"),
    );
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "comment",
            "add",
            "--target",
            "desc",
            "--from",
            "L1-C1",
            "--to",
            "L1-C1",
        ],
        Some("external note"),
    );
    let frame = client
        .next_named("comment", Duration::from_secs(2))
        .expect("external comment event");
    assert_eq!(frame.data_json()["kind"], "created");
    assert!(
        client.next_frame(Duration::from_millis(800)).is_none(),
        "no task event accompanies an external comment (revision unmoved)"
    );

    // An external soft delete surfaces as `deleted` even though the
    // store never bumps modified_at for it.
    cli(&server, &["task", &r("TCK-0002"), "delete"], None);
    let frame = client
        .next_named("task", Duration::from_secs(2))
        .expect("synthetic deleted event");
    assert_eq!(frame.data_json()["kind"], "deleted");
    assert_eq!(frame.data_json()["id"], json!(r("TCK-0002")));
}

/// The agent-in-terminal Q&A flow (Run 2 finding 1): CLI-subprocess
/// comment/question MUTATIONS — `comment edit|close|reopen|remove`,
/// `question answer|approve|resolve|reopen` — each surface as ONE per-ticket
/// event within the 1 s budget (child ops never bump the ticket
/// revision, so the child-fingerprint sweep owns them).
#[test]
fn cli_child_mutations_surface_quickly() {
    let server = spawn_server(&[]);
    let id = seed_child_rows(&server);

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    let mut op = |args: &[&str], event: &str, kind: &str| {
        let started = Instant::now();
        cli(&server, args, None);
        expect_child_event(&mut client, event, kind, &id, started);
        assert!(
            client.next_frame(Duration::from_millis(600)).is_none(),
            "one op = one event (no duplicate for {kind})"
        );
    };

    op(
        &[
            "task",
            &r("TCK-0001"),
            "comment",
            "edit",
            "c-000001",
            "--text",
            "edited note, now longer",
        ],
        "comment",
        "updated",
    );
    op(
        &["task", &r("TCK-0001"), "comment", "close", "c-000001"],
        "comment",
        "closed",
    );
    op(
        &["task", &r("TCK-0001"), "comment", "reopen", "c-000001"],
        "comment",
        "reopened",
    );
    op(
        &["task", &r("TCK-0001"), "comment", "remove", "c-000001"],
        "comment",
        "deleted",
    );
    op(
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "answer",
            "q-000001",
            "--text",
            "yes, after review",
        ],
        "question",
        "answered",
    );
    op(
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "approve",
            "q-000001",
            "--suggestion",
            "1",
        ],
        "question",
        "approved",
    );
    op(
        &["task", &r("TCK-0001"), "question", "resolve", "q-000001"],
        "question",
        "resolved",
    );
    // TCK-0106: the reopen announces itself (the reopen mass moved), not
    // as an answer op (its resolved → answered flip is credited back).
    op(
        &["task", &r("TCK-0001"), "question", "reopen", "q-000001"],
        "question",
        "reopened",
    );
}

/// API parity for child mutations (finding 1's flip side): the direct
/// in-process event is the ONLY event — the fingerprint sweep's
/// synthetic twin is suppressed by the ring (the quiet windows).
#[test]
fn api_child_mutations_stay_single_events() {
    let server = spawn_server(&[]);
    let id = seed_child_rows(&server);

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    api(
        &server,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/comments/c-000001"),
        json!({ "text": "api edited, rather longer" }),
    );
    let frame = client
        .next_named("comment", Duration::from_secs(2))
        .expect("direct comment updated event");
    let data = frame.data_json();
    assert_eq!(data["kind"], "updated");
    assert_eq!(data["id"], r("c-000001"));
    assert_eq!(data["ticket"], id.as_str());
    let extra = client.next_frame(Duration::from_millis(800));
    assert!(
        extra.is_none(),
        "the watcher must not add a synthetic twin for an in-process edit: {:?}",
        extra.map(|frame| frame.data_json())
    );

    api(
        &server,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/comments/c-000001"),
        json!({ "status": "closed" }),
    );
    let frame = client
        .next_named("comment", Duration::from_secs(2))
        .expect("direct comment closed event");
    assert_eq!(frame.data_json()["kind"], "closed");
    assert!(
        client.next_frame(Duration::from_millis(800)).is_none(),
        "no synthetic twin after an in-process close"
    );

    api(
        &server,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/answer"),
        json!({ "text": "api answer, sufficiently long" }),
    );
    let frame = client
        .next_named("question", Duration::from_secs(2))
        .expect("direct question answered event");
    let data = frame.data_json();
    assert_eq!(data["kind"], "answered");
    assert_eq!(data["id"], r("q-000001"));
    assert!(
        client.next_frame(Duration::from_millis(800)).is_none(),
        "no synthetic twin after an in-process answer"
    );
    api(
        &server,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/resolve"),
        json!({}),
    );
    let frame = client
        .next_named("question", Duration::from_secs(2))
        .expect("direct question resolved event");
    assert_eq!(frame.data_json()["kind"], "resolved");
    api(
        &server,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/reopen"),
        json!({}),
    );
    let frame = client
        .next_named("question", Duration::from_secs(2))
        .expect("direct question reopened event");
    assert_eq!(frame.data_json()["kind"], "reopened");
    assert!(
        client.next_frame(Duration::from_millis(800)).is_none(),
        "no synthetic twin after an in-process reopen"
    );
}

/// TCK-0025's Run 2 finding (the first-flip swallow): an insert batch
/// from empty announces every `created`, and the FIRST mutation after
/// the batch announces exactly one event. The old reconcile scanned the
/// child fingerprints with the OLD rowid watermark in the same pass
/// whose insert sweep advanced it, so a ticket with no baseline print
/// (booted from empty) had its first post-batch scan record the
/// baseline and DROP the delta — `question add` ×2 then `answer q1`
/// produced zero frames while every later flip announced.
#[test]
fn first_question_flip_after_insert_batch_is_announced() {
    let server = spawn_server(&[]);
    cli(&server, &["task", "new", "first flip"], None);
    cli(
        &server,
        &["task", &r("TCK-0001"), "desc", "set"],
        Some("hello line\n"),
    );

    // Connect BEFORE any question exists: the hub's boot snapshot has
    // no question baseline for the ticket.
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    // The insert batch from empty: two CLI `question add`s.
    for prompt in ["ship it?", "really?"] {
        cli(
            &server,
            &["task", &r("TCK-0001"), "question", "add"],
            Some(&format!(
                r#"{{"question":"{prompt}","suggestions":[{{"text":"yes"}}]}}"#
            )),
        );
    }
    for id in ["q-000001", "q-000002"] {
        let frame = client
            .next_named("question", Duration::from_secs(2))
            .unwrap_or_else(|| panic!("no created frame for {id}"));
        let data = frame.data_json();
        assert_eq!(data["kind"], "created", "{data}");
        assert_eq!(data["id"], r(id), "{data}");
    }

    // THE probe: answer the first question → exactly ONE event (the
    // old code delivered ZERO here), kind `answered`, the ticket named,
    // no row id.
    let started = Instant::now();
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "answer",
            "q-000001",
            "--text",
            "yes, after review",
        ],
        None,
    );
    expect_child_event(&mut client, "question", "answered", &r("TCK-0001"), started);
    assert!(
        client.next_frame(Duration::from_millis(600)).is_none(),
        "exactly one event for the first flip after the batch"
    );

    // Every later flip keeps announcing (the probe's tail).
    let started = Instant::now();
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "resolve", "q-000001"],
        None,
    );
    expect_child_event(&mut client, "question", "resolved", &r("TCK-0001"), started);
}

/// The comments twin of the first-flip probe: `comment add` ×2 from
/// empty, then `close` on the first → exactly one `closed` event (the
/// swallow applied to the comment fingerprints the same way).
#[test]
fn first_comment_flip_after_insert_batch_is_announced() {
    let server = spawn_server(&[]);
    cli(&server, &["task", "new", "comment flip"], None);
    cli(
        &server,
        &["task", &r("TCK-0001"), "desc", "set"],
        Some("hello line\n"),
    );

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    for text in ["first note", "second note"] {
        cli(
            &server,
            &[
                "task",
                &r("TCK-0001"),
                "comment",
                "add",
                "--target",
                "desc",
                "--from",
                "L1-C1",
                "--to",
                "L1-C5",
            ],
            Some(text),
        );
    }
    for id in ["c-000001", "c-000002"] {
        let frame = client
            .next_named("comment", Duration::from_secs(2))
            .unwrap_or_else(|| panic!("no created frame for {id}"));
        let data = frame.data_json();
        assert_eq!(data["kind"], "created", "{data}");
        assert_eq!(data["id"], r(id), "{data}");
    }

    let started = Instant::now();
    cli(
        &server,
        &["task", &r("TCK-0001"), "comment", "close", "c-000001"],
        None,
    );
    expect_child_event(&mut client, "comment", "closed", &r("TCK-0001"), started);
    assert!(
        client.next_frame(Duration::from_millis(600)).is_none(),
        "exactly one event for the first comment flip after the batch"
    );

    let started = Instant::now();
    cli(
        &server,
        &["task", &r("TCK-0001"), "comment", "reopen", "c-000001"],
        None,
    );
    expect_child_event(&mut client, "comment", "reopened", &r("TCK-0001"), started);
}

/// TCK-0027's Run 2 finding 1 (the loop's cadence repro): rapid
/// same-ticket question mutations — each burst fired without waiting
/// between its moves, so the 250 ms watcher legitimately sees several
/// deltas in ONE fingerprint window — announce EVERY mutation exactly
/// once, none consumed. Before the fix the ranked single kind (and the
/// seed's absorb of just-inserted mutations, and the prior scan's
/// same-kind ring twin) silently swallowed the losers: the feed stays
/// "connected", so the SPA never learns (the loop's closing beat died
/// here 9/25 rounds in the verifier's plain-HTTP repro). Bursts: add +
/// answer; the loop's own add → API approve → CLI resolve; answer +
/// resolve of a baselined question; approve + resolve of another.
#[test]
fn rapid_same_ticket_question_bursts_announce_every_op() {
    let server = spawn_server(&[]);
    seed_child_rows(&server);
    // A second baselined open question for the approve+resolve burst.
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "add"],
        Some(r#"{"question":"second baselined?","suggestions":[{"text":"yes"}]}"#),
    );

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    /// Collect `count` question frames as a sorted (kind, has-id)
    /// multiset — order across sources (in-process vs watcher) is not
    /// deterministic, identity is.
    fn collect(client: &mut SseClient, count: usize, what: &str) -> Vec<(String, bool)> {
        let mut seen: Vec<(String, bool)> = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(4);
        while seen.len() < count {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or(Duration::from_millis(1));
            let frame = client
                .next_named("question", remaining)
                .unwrap_or_else(|| panic!("{what}: only {seen:?} of {count} events"));
            let data = frame.data_json();
            assert_eq!(data["ticket"], json!(r("TCK-0001")), "{what}: {data}");
            seen.push((
                data["kind"].as_str().expect("kind").to_string(),
                data.get("id").is_some(),
            ));
        }
        seen.sort();
        seen
    }

    // Burst 1: CLI add + CLI answer inside one window — the exact-id
    // `created` AND the flip (the old seed absorb consumed the flip).
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "add"],
        Some(r#"{"question":"rushed one?"}"#),
    );
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "answer",
            "q-000003",
            "--text",
            "rushed answer",
        ],
        None,
    );
    assert_eq!(
        collect(&mut client, 2, "add+answer"),
        vec![("answered".into(), false), ("created".into(), true)],
        "add+answer in one window: created AND answered, none consumed"
    );
    let echo = client.next_frame(Duration::from_millis(600));
    assert!(echo.is_none(), "add+answer may not echo: {echo:?}");

    // Burst 2: THE LOOP's own cadence — CLI add, API approve (the
    // in-process twin), CLI resolve: three mutations, three events (the
    // synthetic `approved` suppresses against the in-process twin; the
    // resolve must survive the approve in the same window).
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "add"],
        Some(r#"{"question":"whole loop?","suggestions":[{"text":"yes"},{"text":"no"}]}"#),
    );
    api(
        &server,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000004/approve"),
        json!({"suggestion": 1}),
    );
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "resolve", "q-000004"],
        None,
    );
    assert_eq!(
        collect(&mut client, 3, "add+approve+resolve"),
        vec![
            ("approved".into(), true),
            ("created".into(), true),
            ("resolved".into(), false),
        ],
        "the whole loop in one window announces all three mutations once"
    );
    let echo = client.next_frame(Duration::from_millis(600));
    assert!(echo.is_none(), "the loop burst may not echo: {echo:?}");

    // Burst 3: answer + resolve of the BASELINED q-000001 — the
    // per-dimension diff must announce both kinds (the old ranked diff
    // kept only `resolved`).
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "answer",
            "q-000001",
            "--text",
            "answered at last",
        ],
        None,
    );
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "resolve", "q-000001"],
        None,
    );
    assert_eq!(
        collect(&mut client, 2, "answer+resolve"),
        vec![("answered".into(), false), ("resolved".into(), false)],
    );
    let echo = client.next_frame(Duration::from_millis(600));
    assert!(echo.is_none(), "answer+resolve may not echo: {echo:?}");

    // Burst 4: approve + resolve of the BASELINED q-000002 — and the
    // `resolved` here must not be swallowed by burst 3's `resolved` ring
    // twin (the phase-1 floor predates the prior scan's own emissions —
    // the consecutive same-kind window).
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "approve",
            "q-000002",
            "--suggestion",
            "1",
        ],
        None,
    );
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "resolve", "q-000002"],
        None,
    );
    assert_eq!(
        collect(&mut client, 2, "approve+resolve"),
        vec![("approved".into(), false), ("resolved".into(), false)],
        "approve+resolve in one window, and after a prior resolve — none consumed"
    );
    let echo = client.next_frame(Duration::from_millis(600));
    assert!(echo.is_none(), "approve+resolve may not echo: {echo:?}");
}

/// A `Last-Event-ID` AHEAD of the newest seq (Run 2 finding 3) must not
/// silence the connection forever: the id clamps to newest, the server
/// says so with an honest gap frame, and live events flow afterwards.
#[test]
fn future_last_event_id_clamps_and_streams() {
    let server = spawn_server(&[]);
    let mut seeding = SseClient::connect(server.port, &[]);
    let _ = seeding.next_frame(Duration::from_secs(2)); // hello (+ hub creation)
    drop(seeding);
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({ "title": "one" }),
    );
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({ "title": "two" }),
    );
    // Two events exist: the newest allocated seq is 2.

    let mut client = SseClient::connect(server.port, &[("last-event-id", "999999")]);
    let hello = client.next_frame(Duration::from_secs(2)).expect("hello");
    assert_eq!(hello.id, Some(2), "the resume floor clamps to newest");
    let gap = client
        .next_frame(Duration::from_secs(2))
        .expect("gap frame");
    assert_eq!(gap.event.as_deref(), Some("gap"));
    let data = gap.data_json();
    assert!(
        data["reason"]
            .as_str()
            .expect("reason")
            .starts_with("Last-Event-ID is ahead"),
        "gap payload: {data}"
    );
    assert!(
        gap.id.is_none(),
        "a gap carries no id (the client keeps its last real event)"
    );

    // The old failure mode: every live event sat at/below the future
    // floor and was Skip'ed forever. Now they flow.
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({ "title": "three" }),
    );
    let frame = client
        .next_named("task", Duration::from_secs(2))
        .expect("live events flow after the clamp");
    assert_eq!(frame.data_json()["id"], json!(r("TCK-0003")));
    assert!(frame.id.unwrap_or(0) > 2, "seqs continue past the clamp");
}

/// A stale resume after a server restart (Run 2 finding 4): the new
/// hub's ring is empty and the underflow check cannot fire, so the old
/// code silently streamed nothing. Now the reconnect gets an honest gap
/// (the refetch nudge — writes from the downtime are NOT replayable),
/// the forced reconcile runs, and live events continue on the persisted
/// seq line.
#[cfg(unix)]
#[test]
fn stale_resume_after_restart_gets_gap_and_lives() {
    let registry = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let spa = tempdir().expect("spa tempdir");
    std::fs::write(spa.path().join("index.html"), "<html>spa</html>").expect("spa index");
    let registry_file = registry.path().join("projects.toml");
    run_cli(&registry_file, project.path(), ["init", "TCK"], None);

    // Generation one: two events (seqs 1 and 2) land in the ring and
    // the persistent counter.
    let mut first = spawn_generation(&registry_file, project.path(), spa.path());
    let mut seeding = SseClient::connect(first.port, &[]);
    let _ = seeding.next_frame(Duration::from_secs(2)); // hello
    for title in ["before restart one", "before restart two"] {
        let reply = request(
            first.port,
            "POST",
            "/api/projects/TCK/tasks",
            &[("content-type", "application/json")],
            Some(&format!(r#"{{"title":"{title}"}}"#)),
        );
        assert_eq!(reply.status, 200, "{}", reply.body_str());
        let frame = seeding
            .next_named("task", Duration::from_secs(2))
            .expect("pre-restart event");
        assert!(frame.id.unwrap_or(0) <= 2);
    }
    drop(seeding);

    // A clean stop, a write DURING downtime (no listener → no events,
    // but the world moves), and a fresh process on the same dirs.
    send_sigterm(&first.child);
    let code = wait_within(&mut first.child, Duration::from_secs(2));
    assert_eq!(code, 0);
    drop(first);
    run_cli(
        &registry_file,
        project.path(),
        ["task", "new", "written during downtime"],
        None,
    );

    let second = spawn_generation(&registry_file, project.path(), spa.path());
    let mut client = SseClient::connect(second.port, &[("last-event-id", "1")]);
    let hello = client.next_frame(Duration::from_secs(2)).expect("hello");
    assert_eq!(hello.id, Some(1), "the stale resume id stays the floor");
    let gap = client
        .next_frame(Duration::from_secs(2))
        .expect("gap frame");
    assert_eq!(gap.event.as_deref(), Some("gap"));
    let data = gap.data_json();
    assert!(
        data["reason"].as_str().expect("reason").contains("reset"),
        "gap payload: {data}"
    );
    assert!(
        client.next_frame(Duration::from_millis(600)).is_none(),
        "the boot-baselined reconcile adds nothing beyond the gap nudge"
    );

    // Live events continue on the persisted seq line (next is 3).
    let reply = request(
        second.port,
        "POST",
        "/api/projects/TCK/tasks",
        &[("content-type", "application/json")],
        Some(r#"{"title":"after restart"}"#),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let frame = client
        .next_named("task", Duration::from_secs(2))
        .expect("live events flow after the restart gap");
    assert_eq!(frame.data_json()["id"], json!(r("TCK-0004")));
    assert_eq!(
        frame.id,
        Some(3),
        "seqs continue from the persisted counter"
    );
}

/// Per-ticket ordering across BOTH write sources: six sequential
/// mutations (alternating API/CLI), each waited for before the next —
/// the ticket revision recorded after each mutation must be exactly
/// what its event carries, in order. (Unwaited bursts may legitimately
/// coalesce intermediate states between watcher ticks — identity events
/// promise the final state, never every intermediate.)
#[test]
fn per_ticket_ordering_across_api_and_cli() {
    let server = spawn_server(&[]);
    let created = api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "ordering target"}),
    );
    let id = created.json()["data"]["id"]
        .as_str()
        .expect("id")
        .to_string();

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    for round in 0..6u32 {
        let status = if round % 4 == 1 { "doing" } else { "todo" };
        if round % 2 == 0 {
            api(
                &server,
                "PATCH",
                &format!("/api/projects/TCK/tasks/{id}"),
                json!({"title": format!("v{round}")}),
            );
        } else {
            cli(&server, &["task", &id, "move", status], None);
        }
        let shown = request(
            server.port,
            "GET",
            &format!("/api/projects/TCK/tasks/{id}"),
            &[],
            None,
        );
        let expected_rev = shown.json()["data"]["ticket"]["revision"]
            .as_str()
            .expect("revision")
            .to_string();
        let frame = client
            .next_named("task", Duration::from_secs(3))
            .expect("one event per waited mutation");
        let data = frame.data_json();
        assert_eq!(data["id"], id.as_str());
        assert_eq!(data["kind"], "updated");
        assert_eq!(
            data["rev"].as_str().expect("rev"),
            expected_rev,
            "round {round}: the event must carry the mutation's revision, in order"
        );
    }
    assert!(
        client.next_frame(Duration::from_millis(800)).is_none(),
        "no stray events after the six mutations"
    );
}

/// 100 rapid writes across both sources: a live reader loses nothing
/// (every id exactly once — the dedupe contract), and a `Last-Event-ID`
/// reconnect replays the full set from the ring.
#[test]
fn hundred_rapid_writes_no_loss_and_replay() {
    let server = spawn_server(&[]);
    let mut client = SseClient::connect(server.port, &[]);
    let hello = client.next_frame(Duration::from_secs(2)).expect("hello");
    let resume = hello.id.expect("hello id");

    const TOTAL: usize = 100;
    let mut expected = std::collections::HashSet::new();
    for index in 0..TOTAL {
        let title = format!("rapid {index:03}");
        if index % 5 == 0 {
            // CLI-subprocess write (watcher-synthetic events).
            cli(&server, &["task", "new", &title], None);
        } else {
            // API write (direct in-process events).
            let created = api(
                &server,
                "POST",
                "/api/projects/TCK/tasks",
                json!({ "title": title }),
            );
            let _ = created;
        }
    }
    // TCK-0128: the wrappers learned each created id, in creation order.
    for index in 0..TOTAL {
        expected.insert(r(&format!("TCK-{:0>4}", index + 1)));
    }

    let mut seen: Vec<String> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    while seen.len() < TOTAL {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or(Duration::from_millis(1));
        let frame = client
            .next_named("task", remaining)
            .expect("100 created events");
        assert_eq!(frame.data_json()["kind"], "created");
        seen.push(frame.data_json()["id"].as_str().expect("id").to_string());
    }
    let unique: std::collections::HashSet<_> = seen.iter().cloned().collect();
    assert_eq!(unique.len(), TOTAL, "ids must be unique (no duplicates)");
    let expected: Vec<String> = expected.into_iter().collect();
    for id in &expected {
        assert!(seen.contains(id), "lost event for {id}");
    }

    // The reconnect replay: from the hello's id, the whole run is in the
    // ring (100 < 1000), no gap frame, no duplicates.
    let mut replayed = SseClient::connect(server.port, &[("last-event-id", &resume.to_string())]);
    let _ = replayed.next_frame(Duration::from_secs(2)).expect("hello");
    let mut replay_ids: Vec<String> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while replay_ids.len() < TOTAL {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or(Duration::from_millis(1));
        let frame = replayed.next_frame(remaining).expect("replayed events");
        assert_ne!(frame.event.as_deref(), Some("gap"), "ring covers the run");
        if frame.event.as_deref() == Some("task") {
            replay_ids.push(frame.data_json()["id"].as_str().expect("id").to_string());
        }
    }
    let unique: std::collections::HashSet<_> = replay_ids.iter().cloned().collect();
    assert_eq!(unique.len(), TOTAL);
    for id in &expected {
        assert!(replay_ids.contains(id), "replay lost {id}");
    }
}

/// `Last-Event-ID` mid-stream reconnect: events missed while offline
/// replay exactly once, then the live tail continues.
#[test]
fn last_event_id_reconnect_mid_stream() {
    let server = spawn_server(&[]);
    let mut first = SseClient::connect(server.port, &[]);
    let _ = first.next_frame(Duration::from_secs(2)); // hello

    for index in 0..3 {
        api(
            &server,
            "POST",
            "/api/projects/TCK/tasks",
            json!({"title": format!("offline {index}")}),
        );
        let frame = first
            .next_named("task", Duration::from_secs(2))
            .expect("event before the drop");
        let _ = frame;
    }
    let resume = 3u64; // the third event's seq (1-based, nothing else emitted)
    drop(first); // the connection dies mid-stream

    // Two writes while nobody listens: the hub + ring persist.
    for index in 3..5 {
        api(
            &server,
            "POST",
            "/api/projects/TCK/tasks",
            json!({"title": format!("offline {index}")}),
        );
    }

    let mut second = SseClient::connect(server.port, &[("last-event-id", &resume.to_string())]);
    let hello = second.next_frame(Duration::from_secs(2)).expect("hello");
    // The floor covers the replayed seqs too (the double-delivery fix):
    // the replay is about to deliver 4 and 5, so an EventSource that
    // auto-reconnects off this hello resumes after 5, not after 3.
    assert_eq!(hello.id, Some(5), "hello carries the post-replay floor");

    let mut replayed = Vec::new();
    while replayed.len() < 2 {
        let frame = second
            .next_frame(Duration::from_secs(3))
            .expect("replayed events");
        if frame.event.as_deref() == Some("task") {
            replayed.push(frame.data_json()["id"].as_str().expect("id").to_string());
        }
    }
    assert_eq!(replayed, vec![r("TCK-0004"), r("TCK-0005")]);

    // The live tail continues after the replay.
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "back live"}),
    );
    let frame = second
        .next_named("task", Duration::from_secs(2))
        .expect("live event after replay");
    assert_eq!(frame.data_json()["id"], json!(r("TCK-0006")));
}

/// The idle stream is silent (the watcher's cheap `data_version` path
/// emits nothing when nothing changed).
#[test]
fn idle_stream_emits_nothing() {
    let server = spawn_server(&[]);
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello
    assert!(
        client.next_frame(Duration::from_millis(1500)).is_none(),
        "an idle stream must stay silent (default heartbeat is 15 s)"
    );
}

/// The heartbeat comment (interval injected via the test hook): bare
/// `:` comments, no data, repeating.
#[test]
fn heartbeat_comments_arrive() {
    let server = spawn_server(&[("TICKET_SSE_HEARTBEAT_MS", "300")]);
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello
    let first = client
        .next_frame(Duration::from_secs(2))
        .expect("first heartbeat");
    assert!(first.comment, "heartbeat is a comment frame");
    assert!(first.data.is_none());
    assert!(first.event.is_none());
    let second = client
        .next_frame(Duration::from_secs(2))
        .expect("second heartbeat");
    assert!(second.comment);
}

/// SIGTERM ends every open stream (clean EOF, no hang) and the server
/// exits 0 — the graceful drain never waits out its deadline on a live
/// SSE connection.
#[cfg(unix)]
#[test]
fn shutdown_drops_streams_cleanly() {
    let mut server = spawn_server(&[]);
    let mut one = SseClient::connect(server.port, &[]);
    let mut two = SseClient::connect(server.port, &[]);
    let _ = one.next_frame(Duration::from_secs(2));
    let _ = two.next_frame(Duration::from_secs(2));

    let signalled = Instant::now();
    send_sigterm(&server.child);

    assert!(
        one.ends_within(Duration::from_secs(2)),
        "first stream did not end on shutdown"
    );
    assert!(
        two.ends_within(Duration::from_secs(2)),
        "second stream did not end on shutdown"
    );
    let code = wait_within(&mut server.child, Duration::from_secs(2));
    assert_eq!(code, 0);
    assert!(
        signalled.elapsed() < Duration::from_millis(1900),
        "exit took {:?} after SIGTERM — over the 2 s budget",
        signalled.elapsed()
    );
}

/// The path selects the feed (`/api/projects/ALP/events`, TCK-nmah):
/// events are per project, two clients on the same project both
/// converge, and the other project's writes stay invisible. A stray
/// `X-Ticket-Project` header selects nothing.
#[test]
fn project_path_selects_an_isolated_feed() {
    // A second project in the server's registry.
    let registry = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let alp = tempdir().expect("alp tempdir");
    let spa = tempdir().expect("spa tempdir");
    std::fs::write(spa.path().join("index.html"), "<html>spa</html>").expect("spa index");
    let registry_file = registry.path().join("projects.toml");
    run_cli(&registry_file, project.path(), ["init", "TCK"], None);
    run_cli(&registry_file, alp.path(), ["init", "ALP"], None);

    let mut command = {
        let mut c = Command::new(BIN);
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("TICKET_ACTOR");
        c
    };
    command
        .env("TICKET_REGISTRY", &registry_file)
        .env("TICKET_SPA_DIR", spa.path())
        .current_dir(&project)
        .args(["serve", "--port", "0", "--no-open"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn serve");
    let stderr = child.stderr.take().expect("stderr");
    let mut reader = BufReader::new(stderr);
    let mut startup = String::new();
    reader.read_line(&mut startup).expect("startup line");
    let port: u16 = startup
        .rsplit(':')
        .next()
        .and_then(|tail| tail.trim().parse().ok())
        .unwrap_or_else(|| panic!("no port: {startup:?}"));
    let mut registry_line = String::new();
    reader.read_line(&mut registry_line).expect("registry line");

    let mut server = SseServer {
        child,
        port,
        root: project.path().to_path_buf(),
        registry_file,
        alp_root: None,
        _stderr: reader,
        _project: project,
        _registry: registry,
        _spa: spa,
    };
    // Redirect the served root at ALP for CLI writes (the ALP tempdir
    // must outlive `server`; SseServer owns its tempdirs, so write via
    // alp's own root through the registry).
    let alp_root = alp.keep();
    server.alp_root = Some(alp_root);

    let mut one = SseClient::connect_to(server.port, "ALP", &[]);
    let hello = one.next_frame(Duration::from_secs(3)).expect("hello");
    assert_eq!(hello.data_json()["project"], "ALP");
    let mut two = SseClient::connect_to(server.port, "ALP", &[("x-ticket-project", "TCK")]);
    let hello = two.next_frame(Duration::from_secs(3)).expect("hello");
    assert_eq!(
        hello.data_json()["project"],
        "ALP",
        "the header selects nothing"
    );

    // A CLI write IN ALP: both ALP clients see it within the budget.
    let alp_registry = server.registry_file.clone();
    let started = Instant::now();
    let alp_root = server.alp_root.clone().expect("alp root");
    let output = run_cli(&alp_registry, &alp_root, ["task", "new", "in alp"], None);
    assert_eq!(output.status.code(), Some(0));
    let frame = one
        .next_named("task", Duration::from_secs(2))
        .expect("alp event on client one");
    assert_eq!(frame.data_json()["id"], json!(r("ALP-0001")));
    let frame = two
        .next_named("task", Duration::from_secs(2))
        .expect("alp event on client two");
    assert_eq!(frame.data_json()["id"], json!(r("ALP-0001")));
    assert!(started.elapsed() < Duration::from_secs(2));

    // A write in the PRIMARY project: invisible on the ALP feed.
    let reply = request(
        server.port,
        "POST",
        "/api/projects/TCK/tasks",
        &[("content-type", "application/json")],
        Some(r#"{"title":"in tck"}"#),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    assert!(
        one.next_frame(Duration::from_millis(800)).is_none(),
        "cross-project events must not leak into another project's feed"
    );
}

/// An unknown project code answers with the house NotFound envelope,
/// like every other /api surface.
#[test]
fn unknown_project_is_the_house_not_found() {
    let server = spawn_server(&[]);
    let mut client = SseClient::connect_to(server.port, "NOPE", &[]);
    assert_eq!(client.status, 404);
    let reply_body = read_rest_as_json(&mut client);
    assert_eq!(reply_body["error"]["code"], "not-found");
    assert!(reply_body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("NOPE"));
}

/// The old unprefixed feed is not routed (TCK-nmah): no default project.
#[test]
fn unprefixed_events_route_is_a_routing_404() {
    let server = spawn_server(&[]);
    let reply = request(server.port, "GET", "/api/events", &[], None);
    assert_eq!(reply.status, 404, "{}", reply.body_str());
    assert!(reply.body_str().contains("/api/projects/{CODE}/"));
}

/// Drain an error (non-streaming) response as JSON — the envelope is a
/// plain body.
fn read_rest_as_json(client: &mut SseClient) -> Value {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !client.eof && Instant::now() < deadline {
        client.pull_raw(deadline);
    }
    client.decode_available();
    serde_json::from_slice(&client.pending).expect("envelope json")
}

// --- TCK-0031: external registry writes reach connected views ---------------------

/// The GATE-3 MEDIUM staleness finding, closed: an external (CLI-process)
/// theme write — the exact case that left a CONNECTED theme manager stale
/// forever — surfaces as an id-less `theme` synthetic within the watcher
/// budget, for every mutation kind (rename = mass move, add/delete =
/// count move). The client refetches `/api/projects/TCK/themes`; no SPA change was
/// needed.
#[test]
fn external_theme_writes_reach_connected_views() {
    let server = spawn_server(&[]);
    cli(&server, &["task", "new", "Theme probe"], None);

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    // External rename (same length change AND different length both move
    // the FNV mass — use a same-length one to pin the hash, not lengths).
    let started = Instant::now();
    cli(
        &server,
        &["theme", "rename", "core", "--name", "Kernl"],
        None,
    );
    let frame = client
        .next_named("theme", Duration::from_secs(2))
        .expect("theme event for the external rename");
    assert_eq!(frame.data_json()["kind"], "updated");
    assert!(
        frame.data_json().get("id").is_none(),
        "the aggregate synthetic carries no slug: {}",
        frame.data_json()
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "external rename took {:?} to surface",
        started.elapsed()
    );
    assert!(
        client.next_frame(Duration::from_millis(700)).is_none(),
        "one rename = one event, no synthetic duplicate"
    );

    cli(&server, &["theme", "add", "Fresh coat"], None);
    let frame = client
        .next_named("theme", Duration::from_secs(2))
        .expect("theme event for the external add");
    assert_eq!(frame.data_json()["kind"], "created");

    cli(&server, &["theme", "delete", "fresh-coat"], None);
    let frame = client
        .next_named("theme", Duration::from_secs(2))
        .expect("theme event for the external delete");
    assert_eq!(frame.data_json()["kind"], "deleted");
    assert!(
        client.next_frame(Duration::from_millis(700)).is_none(),
        "no further theme events"
    );
}

/// TCK-0132: an external `ticket sync` that IMPORTS a hand-edited theme
/// file and a hand-edited `blocks:` line writes the database through the
/// store (no in-process emit) — the existing theme and link fingerprints
/// surface both as synthetics, so connected views refetch.
#[test]
fn external_sync_imports_of_themes_and_links_reach_connected_views() {
    let server = spawn_server(&[]);
    cli(&server, &["task", "new", "Holder"], None);
    cli(&server, &["task", "new", "Target"], None);
    cli(&server, &["sync"], None); // writes `_themes/` (the upgrade catch-up)
    let task_dir = server.root.join("docs/tasks");

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    let core = task_dir.join("_themes/core.toml");
    let text = std::fs::read_to_string(&core).expect("core.toml");
    std::fs::write(&core, text.replace("\"Core\"", "\"Kernel\"")).unwrap();
    cli(&server, &["sync"], None);
    let frame = client
        .next_named("theme", Duration::from_secs(2))
        .expect("theme event for the imported theme file");
    assert_eq!(frame.data_json()["kind"], "updated");

    let holder = std::fs::read_dir(&task_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.to_string_lossy().ends_with("-Holder"))
        .expect("holder dir");
    let md = std::fs::read_to_string(holder.join("ticket.md")).unwrap();
    std::fs::write(
        holder.join("ticket.md"),
        md.replace("blocks: []", &r("blocks: [TCK-0002]")),
    )
    .unwrap();
    cli(&server, &["sync"], None);
    let frame = client
        .next_named("link", Duration::from_secs(2))
        .expect("link event for the imported blocks edge");
    assert_eq!(frame.data_json()["kind"], "changed");
}

/// The asset twin (TCK-0087): an external CLI `asset add` touches no
/// ticket row the revision covers, so the per-ticket asset fingerprint is
/// what surfaces it — one id-less `changed` event naming the ticket.
#[test]
fn external_asset_writes_reach_connected_views() {
    let server = spawn_server(&[]);
    cli(&server, &["task", "new", "Asset probe"], None);
    let png = server.root.join("probe.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\nprobe-bytes").expect("write asset source");

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "asset",
            "add",
            png.to_str().expect("utf8"),
        ],
        None,
    );
    let frame = client
        .next_named("asset", Duration::from_secs(2))
        .expect("asset event for the external add");
    assert_eq!(frame.data_json()["kind"], "changed");
    assert_eq!(frame.data_json()["ticket"], json!(r("TCK-0001")));
    assert!(
        client
            .next_named("asset", Duration::from_millis(700))
            .is_none(),
        "one add = one synthetic (the CLI's own in-process path emitted nothing here)"
    );

    // The caption edit (API-only surface) moves the aggregate too.
    let reply = request(
        server.port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/assets/a-000001"),
        &[],
        Some(r#"{"caption":"probed"}"#),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let frame = client
        .next_named("asset", Duration::from_secs(2))
        .expect("asset event for the caption edit");
    assert_eq!(frame.data_json()["kind"], "updated");

    cli(
        &server,
        &["task", &r("TCK-0001"), "asset", "remove", "a-000001"],
        None,
    );
    let frame = client
        .next_named("asset", Duration::from_secs(2))
        .expect("asset event for the external remove");
    // The aggregate cannot name the op — every external move is the same
    // id-less `changed`; the client refetches the ticket family.
    assert_eq!(frame.data_json()["kind"], "changed");
}

/// The link twin: external CLI link add/remove surfaces as one `changed`
/// event PER ENDPOINT (both tickets' fingerprints moved) — the same
/// two-event shape the in-process API ops emit.
#[test]
fn external_link_writes_reach_connected_views() {
    let server = spawn_server(&[]);
    cli(&server, &["task", "new", "Link one"], None);
    cli(&server, &["task", "new", "Link two"], None);

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    let started = Instant::now();
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "link",
            "add",
            "related",
            &r("TCK-0002"),
        ],
        None,
    );
    let mut linked = Vec::new();
    while linked.len() < 2 {
        let frame = client
            .next_named("link", Duration::from_secs(2))
            .expect("link events for both endpoints");
        assert_eq!(frame.data_json()["kind"], "changed");
        linked.push(
            frame.data_json()["ticket"]
                .as_str()
                .expect("ticket")
                .to_string(),
        );
    }
    linked.sort();
    assert_eq!(linked, sorted(vec![r("TCK-0001"), r("TCK-0002")]));
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "external link took {:?} to surface",
        started.elapsed()
    );
    assert!(
        client.next_frame(Duration::from_millis(700)).is_none(),
        "no duplicate link events"
    );

    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "link",
            "remove",
            "related",
            &r("TCK-0002"),
        ],
        None,
    );
    let mut unlinked = Vec::new();
    while unlinked.len() < 2 {
        let frame = client
            .next_named("link", Duration::from_secs(2))
            .expect("link events for both endpoints on removal");
        unlinked.push(
            frame.data_json()["ticket"]
                .as_str()
                .expect("ticket")
                .to_string(),
        );
    }
    unlinked.sort();
    assert_eq!(unlinked, sorted(vec![r("TCK-0001"), r("TCK-0002")]));
}

/// TCK-0116: the watcher's link fingerprint covers the `parents` table —
/// an external CLI parent REPLACE (an in-place update of the child's row:
/// same rowid, same edge count) still surfaces a `changed` event for the
/// child, the old parent and the new parent.
#[test]
fn external_parent_replace_reaches_connected_views() {
    let server = spawn_server(&[]);
    for title in ["Old feature", "New feature", "Slice"] {
        cli(&server, &["task", "new", title], None);
    }
    cli(
        &server,
        &[
            "task",
            &r("TCK-0003"),
            "link",
            "add",
            "parent",
            &r("TCK-0001"),
        ],
        None,
    );
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello
                                                       // Drain whatever the setup writes still announce.
    while client.next_frame(Duration::from_millis(700)).is_some() {}
    cli(
        &server,
        &[
            "task",
            &r("TCK-0003"),
            "link",
            "add",
            "parent",
            &r("TCK-0002"),
        ],
        None,
    );
    let mut moved = Vec::new();
    while moved.len() < 3 {
        let frame = client
            .next_named("link", Duration::from_secs(2))
            .expect("link events for child, old and new parent");
        moved.push(
            frame.data_json()["ticket"]
                .as_str()
                .expect("ticket")
                .to_string(),
        );
    }
    moved.sort();
    let mut want = vec![r("TCK-0001"), r("TCK-0002"), r("TCK-0003")];
    want.sort();
    assert_eq!(moved, want);
}

/// API parity holds for the new fingerprints: an in-process theme rename
/// and an in-process link add stay SINGLE events (one per endpoint for
/// the link) — the watcher's synthetic is deduped against the ring twin.
#[test]
fn api_theme_and_link_writes_stay_single_events_with_fingerprints() {
    let server = spawn_server(&[]);
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "Parity one"}),
    );
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "Parity two"}),
    );

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello
                                                       // Drain the two task-created events the connects straddle.
    let _ = client.next_named("task", Duration::from_secs(2));
    let _ = client.next_named("task", Duration::from_secs(2));

    api(
        &server,
        "PATCH",
        "/api/projects/TCK/themes/core",
        json!({"name": "Renamed live"}),
    );
    let frame = client
        .next_named("theme", Duration::from_secs(2))
        .expect("in-process theme event");
    assert_eq!(frame.data_json()["id"], "core");
    let extra = client.next_frame(Duration::from_millis(700));
    assert!(
        extra.is_none(),
        "no synthetic duplicate after the in-process twin: {extra:?}"
    );

    api(
        &server,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/links"),
        json!({"kind": "related", "other": &r("TCK-0002")}),
    );
    let mut linked = Vec::new();
    while linked.len() < 2 {
        let frame = client
            .next_named("link", Duration::from_secs(2))
            .expect("in-process link events");
        linked.push(frame.data_json()["ticket"].as_str().unwrap().to_string());
    }
    let extra = client.next_frame(Duration::from_millis(700));
    assert!(
        extra.is_none(),
        "no synthetic duplicates after the in-process link twins: {extra:?}"
    );
}

/// TCK-0131: a replayed `discussion.jsonl` (events pulled from another
/// clone, imported by an external `ticket sync`) reaches open browsers
/// through the watcher like any external write — a `created` frame for the
/// new comment and a `closed` flip for an existing one — and replaying
/// the same file again (an idempotent re-sync) announces nothing.
#[test]
fn replayed_discussion_events_announce_and_an_idempotent_replay_is_silent() {
    let server = spawn_server(&[]);
    let id = seed_child_rows(&server);
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    // The "pulled" events: a new comment + a close of the seeded one,
    // appended to the log the way a union merge would.
    let dir = std::fs::read_dir(server.root.join("docs/tasks"))
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("{id}-"))
        })
        .expect("ticket dir")
        .path();
    let log = dir.join("discussion.jsonl");
    let mut text = std::fs::read_to_string(&log).unwrap();
    let ticket = ticket::store::Store::open(&server.root)
        .unwrap()
        .get_ticket(&id)
        .unwrap()
        .unwrap();
    let pulled_add = ticket::discussion::Event::new(
        "2031-01-01T00:00:00Z",
        0,
        "c-p0zz3dk",
        None,
        ticket::discussion::Op::CommentAdd {
            target: "desc".into(),
            rev: ticket.desc_hash.clone(),
            from: "L1-C1".into(),
            to: "L1-C5".into(),
            src: "hello".into(),
            text: "from another clone".into(),
            was: None,
        },
    );
    let pulled_close = ticket::discussion::Event::new(
        "2031-01-01T00:00:00Z",
        1,
        &r("c-000001"),
        None,
        ticket::discussion::Op::CommentClose,
    );
    text.push_str(&pulled_add.line());
    text.push_str(&pulled_close.line());
    std::fs::write(&log, &text).unwrap();

    cli(&server, &["sync"], None);
    let mut seen: Vec<(String, String)> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && seen.len() < 2 {
        let Some(frame) = client.next_named("comment", Duration::from_millis(500)) else {
            continue;
        };
        let data = frame.data_json();
        seen.push((
            data["kind"].as_str().unwrap_or_default().to_string(),
            data["id"].as_str().unwrap_or_default().to_string(),
        ));
    }
    assert!(
        seen.iter()
            .any(|(kind, cid)| kind == "created" && cid == "c-p0zz3dk"),
        "{seen:?}"
    );
    assert!(seen.iter().any(|(kind, _)| kind == "closed"), "{seen:?}");

    // Idempotent replay: the same bytes again — nothing new to announce.
    while client.next_frame(Duration::from_millis(400)).is_some() {}
    cli(&server, &["sync"], None);
    let mut extra = Vec::new();
    while let Some(frame) = client.next_frame(Duration::from_millis(800)) {
        if !frame.comment {
            extra.push(frame.data_json());
        }
    }
    assert!(
        extra.is_empty(),
        "no churn on an idempotent replay: {extra:?}"
    );
}

// --- TCK-0134: the watcher sees pulls ----------------------------------------------

/// A fabricated repository at the served project's root (`.git/HEAD` on
/// `ref`, the ref at `sha`) — the watcher reads HEAD from files only.
fn fabricate_head(root: &Path, branch: &str, sha: &str) {
    let git = root.join(".git");
    std::fs::create_dir_all(git.join("refs/heads")).unwrap();
    std::fs::write(git.join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
    std::fs::write(git.join("refs/heads").join(branch), format!("{sha}\n")).unwrap();
}

const SHA_A: &str = "1111111111111111111111111111111111111111";
const SHA_B: &str = "2222222222222222222222222222222222222222";

/// The mirror directory of `id` under the served project's task dir.
fn ticket_dir(server: &SseServer, id: &str) -> PathBuf {
    std::fs::read_dir(server.root.join("docs/tasks"))
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("{id}-"))
        })
        .expect("ticket dir")
        .path()
}

#[test]
fn a_pulled_head_move_and_new_directory_announce_a_task_event() {
    let server = spawn_server(&[]);
    cli(&server, &["task", "new", "Already here"], None);
    let id = r("TCK-0001");
    fabricate_head(&server.root, "main", SHA_A);
    // A mutation records the fingerprint (first sight).
    cli(&server, &["task", &id, "update"], Some(r#"{"release": 1}"#));
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    // "The pull": HEAD advances and brings a new ticket directory.
    let pulled = "TCK-p0zq";
    let source = ticket_dir(&server, &id);
    let target = server.root.join(format!("docs/tasks/{pulled}-Pulled_In"));
    std::fs::create_dir_all(&target).unwrap();
    let md = std::fs::read_to_string(source.join("ticket.md"))
        .unwrap()
        .replace(&id, pulled)
        .replace("title: Already here", "title: Pulled in");
    std::fs::write(target.join("ticket.md"), md).unwrap();
    std::fs::copy(source.join("history.log"), target.join("history.log")).unwrap();
    fabricate_head(&server.root, "main", SHA_B);

    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let Some(frame) = client.next_named("task", Duration::from_millis(500)) else {
            continue;
        };
        let data = frame.data_json();
        seen.push(data.clone());
        if data["id"] == pulled {
            break;
        }
    }
    assert!(
        seen.iter()
            .any(|data| data["id"] == pulled && data["kind"] == "created"),
        "{seen:?}"
    );
    // Adopted, through the watcher alone.
    let reply = request(
        server.port,
        "GET",
        &format!("/api/projects/TCK/tasks/{pulled}"),
        &[],
        None,
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
}

#[test]
fn a_paused_head_switch_announces_a_sync_event() {
    let server = spawn_server(&[]);
    cli(
        &server,
        &["task", "new", "Drifts on the other branch"],
        None,
    );
    let id = r("TCK-0001");
    fabricate_head(&server.root, "main", SHA_A);
    cli(&server, &["task", &id, "update"], Some(r#"{"release": 1}"#));
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    // "The checkout": another branch, whose ticket.md differs (git writes
    // mtime = now — set it well past the generation).
    let path = ticket_dir(&server, &id).join("ticket.md");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("release: 1", "release: 4")).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(30))
        .unwrap();
    fabricate_head(&server.root, "feature", SHA_B);

    let frame = client
        .next_named("sync", Duration::from_secs(5))
        .expect("a sync event for the paused switch");
    let data = frame.data_json();
    assert_eq!(data["summary"]["conflicts"], 1, "{data}");
    // Nothing was imported behind the user's back.
    let out = run_cli(
        &server.registry_file,
        &server.root,
        ["--json", "task", &id],
        None,
    );
    let shown: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(shown["data"]["ticket"]["release"], 1);
}

// --- TCK-0138: the plan --------------------------------------------------------------

/// An API `PUT /api/projects/TCK/plan` announces one id-less `plan` event (the
/// in-process emit; the watcher's fingerprint twin is deduped), and a
/// CLI-subprocess `plan claim` / `plan clear` surfaces through the
/// watcher's plan fingerprint as the same shape.
#[test]
fn plan_writes_announce_plan_events() {
    let server = spawn_server(&[]);
    cli(&server, &["task", "new", "Planned"], None);
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(Duration::from_secs(2)); // hello

    // In-process: PUT /api/projects/TCK/plan (the body is the plan text).
    let reply = request(
        server.port,
        "PUT",
        "/api/projects/TCK/plan",
        &[],
        Some("## A\n- TCK-0001\n"),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let frame = client
        .next_named("plan", Duration::from_secs(2))
        .expect("plan event for PUT /api/projects/TCK/plan");
    assert_eq!(
        frame.data_json(),
        json!({"type": "plan", "kind": "changed"})
    );
    // No duplicate synthetic twin for the same write.
    assert!(
        client
            .next_named("plan", Duration::from_millis(700))
            .is_none(),
        "one write = one plan event"
    );

    // Cross-process: a CLI claim, then a CLI clear.
    let started = Instant::now();
    let out = {
        let mut c = Command::new(BIN);
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("TICKET_ACTOR", "agent-sse")
            .env("TICKET_REGISTRY", &server.registry_file)
            .env_remove("TICKET_PROJECT")
            .current_dir(&server.root)
            .args(["plan", "claim", "A"])
            .output()
            .expect("spawn")
    };
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let frame = client
        .next_named("plan", Duration::from_secs(2))
        .expect("synthetic plan event for a CLI claim");
    assert_eq!(
        frame.data_json(),
        json!({"type": "plan", "kind": "changed"})
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "external claim took {:?} to surface",
        started.elapsed()
    );
    cli(&server, &["plan", "clear"], None);
    let frame = client
        .next_named("plan", Duration::from_secs(2))
        .expect("synthetic plan event for a CLI clear");
    assert_eq!(frame.data_json()["type"], "plan");
}
