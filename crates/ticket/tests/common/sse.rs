//! TCK-96sw: the recorder SSE client and the quiet barrier, shared by the
//! `api` suite's `sse::` modules and the perf leg.
//!
//! [`SseClient`] speaks real HTTP/1.1 over a plain socket and decodes
//! chunked transfer (the streaming body's only HTTP/1.1 encoding) — the
//! wire contract an `EventSource` sees, without a browser or a pty.
//!
//! **The quiet barrier** ([`assert_quiet`], [`settle`]) replaces timed
//! absence windows (`next_frame(700ms).is_none()`), which pass
//! vacuously when a duplicate arrives late and fail when a slow tick
//! lands a legitimate frame inside them. Instead: two CLI writes to a
//! dedicated [`Sentinel`] ticket, each waited for before the next. The
//! watcher is one sequential task and the broadcast is FIFO, so any
//! frame owed to a write made before sentinel 1 is emitted by a
//! reconcile no later than the one that announces sentinel 1 — and a
//! straggler from that SAME reconcile still precedes sentinel 2, whose
//! write only starts once sentinel 1 was seen. Every frame up to the
//! second sentinel is therefore exactly what the earlier writes caused.
//! Waits are generous (10 s) because they only ever wait for EXPECTED
//! frames; a fast pass costs two watcher ticks.

use std::cell::Cell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::serve::Server;

/// How long a test waits for a frame it EXPECTS (never a silence window).
pub const EXPECT: Duration = Duration::from_secs(10);

/// One parsed SSE frame (`id:`/`event:`/`data:` lines + comments).
#[derive(Debug, Clone)]
pub struct Frame {
    pub id: Option<u64>,
    pub event: Option<String>,
    pub data: Option<String>,
    pub comment: bool,
}

impl Frame {
    pub fn data_json(&self) -> Value {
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
pub struct SseClient {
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
    pub status: u16,
    headers: Vec<(String, String)>,
}

impl SseClient {
    pub fn connect(port: u16, extra_headers: &[(&str, &str)]) -> SseClient {
        SseClient::connect_to(port, "TCK", extra_headers)
    }

    /// [`SseClient::connect`] on project `code`'s feed
    /// (`/api/projects/{code}/events`, TCK-nmah).
    pub fn connect_to(port: u16, code: &str, extra_headers: &[(&str, &str)]) -> SseClient {
        let path = format!("/api/projects/{code}/events");
        SseClient::connect_path(port, &path, extra_headers)
    }

    /// [`SseClient::connect`] on any feed's path.
    pub fn connect_path(port: u16, path: &str, extra_headers: &[(&str, &str)]) -> SseClient {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("read timeout");
        let mut writer = stream.try_clone().expect("clone for writing");
        let mut request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n");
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

    pub fn header(&self, name: &str) -> &str {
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
    pub fn next_frame(&mut self, timeout: Duration) -> Option<Frame> {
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
    pub fn ends_within(&mut self, timeout: Duration) -> bool {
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
    pub fn next_named(&mut self, name: &str, timeout: Duration) -> Option<Frame> {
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

    /// Drain an error (non-streaming) response as JSON — the envelope is
    /// a plain body.
    pub fn read_rest_as_json(&mut self) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.eof && Instant::now() < deadline {
            self.pull_raw(deadline);
        }
        self.decode_available();
        serde_json::from_slice(&self.pending).expect("envelope json")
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

// --- the quiet barrier -----------------------------------------------------------

/// A ticket the barrier writes to (created through the CLI, never
/// learned as a placeholder). Create it BEFORE the client connects, so
/// its `created` frame is not part of the stream under test.
pub struct Sentinel {
    pub id: String,
    root: PathBuf,
    writes: Cell<u32>,
}

impl Sentinel {
    /// Create the sentinel ticket in the project at `root` (inside
    /// `server`'s world).
    pub fn create(server: &Server, root: &Path) -> Sentinel {
        let out = server
            .world
            .cli(root)
            .run(["--json", "task", "new", "SSE sentinel"]);
        out.ok();
        let id = out.json()["data"]["ticket"]["id"]
            .as_str()
            .expect("sentinel id")
            .to_string();
        Sentinel {
            id,
            root: root.to_path_buf(),
            writes: Cell::new(0),
        }
    }

    /// One cross-process write (a `release` bump: a revision move, no
    /// rename) — the watcher announces it as `task updated`.
    fn write(&self, server: &Server) {
        let n = self.writes.get() + 1;
        self.writes.set(n);
        server
            .world
            .cli(&self.root)
            .stdin(format!(r#"{{"release": {n}}}"#))
            .run(["task", &self.id, "update"])
            .ok();
    }

    fn is_mine(&self, frame: &Frame) -> bool {
        frame.event.as_deref() == Some("task")
            && frame
                .data
                .as_deref()
                .and_then(|data| serde_json::from_str::<Value>(data).ok())
                .is_some_and(|data| data["id"] == self.id.as_str())
    }
}

impl Server {
    /// [`Sentinel::create`] in the served (primary) project.
    pub fn sentinel(&self) -> Sentinel {
        Sentinel::create(self, &self.root)
    }
}

/// Run the two-sentinel barrier: every non-sentinel frame it passed
/// (heartbeat comments skipped) — for callers that tolerate (or inspect)
/// what earlier writes still announce — and the second sentinel's frame.
pub fn barrier(
    client: &mut SseClient,
    server: &Server,
    sentinel: &Sentinel,
) -> (Vec<Frame>, Frame) {
    let mut others = Vec::new();
    let mut last = None;
    for round in 1..=2 {
        sentinel.write(server);
        loop {
            let frame = client
                .next_frame(EXPECT)
                .unwrap_or_else(|| panic!("sentinel write {round} never surfaced; saw {others:?}"));
            if sentinel.is_mine(&frame) {
                last = Some(frame);
                break;
            }
            if !frame.comment {
                others.push(frame);
            }
        }
    }
    (others, last.expect("two sentinel rounds"))
}

/// [`barrier`], keeping only the frames it passed.
pub fn settle(client: &mut SseClient, server: &Server, sentinel: &Sentinel) -> Vec<Frame> {
    barrier(client, server, sentinel).0
}

/// The stream carries nothing beyond the two sentinels: no frame (late
/// duplicate, stray synthetic, unattributed gap) is owed to any write
/// made before this call. See the module docs. Returns the second
/// sentinel's frame (its `id:` is the newest seq).
pub fn assert_quiet(client: &mut SseClient, server: &Server, sentinel: &Sentinel) -> Frame {
    let (others, last) = barrier(client, server, sentinel);
    assert!(
        others.is_empty(),
        "expected a quiet stream up to the sentinels, got: {:?}",
        others
            .iter()
            .map(|frame| (frame.event.clone(), frame.data.clone()))
            .collect::<Vec<_>>()
    );
    last
}
