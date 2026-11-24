//! TCK-s15v: an answer that comes before its request's body (SPEC §7
//! "Request boundary"). The body used to meet a closed socket, whose reset
//! cost the client the answer. A connection that takes a second request
//! after the late body proves it was read to its end.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use crate::common;
use common::api::{dump_db_raw, dump_mirror_tree};
use common::serve::{http_get, request_exact, ServeOpts, Server};

/// Far above the server's bound (1 s), for a loaded machine.
const CLOSED: Duration = Duration::from_secs(15);
const TASKS: &str = "/api/projects/TCK/tasks";
const FOREIGN: &str = "Host: 127.0.0.1\r\nOrigin: http://evil.example\r\n";
const OWN: &str = "Host: 127.0.0.1\r\n";

struct Client {
    stream: TcpStream,
    reader: BufReader<TcpStream>,
}

impl Client {
    fn connect(server: &Server) -> Client {
        let stream = TcpStream::connect(("127.0.0.1", server.port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("read timeout");
        stream.set_nodelay(true).expect("nodelay");
        let reader = BufReader::new(stream.try_clone().expect("clone"));
        Client { stream, reader }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).expect("send");
    }

    /// One answer with a `Content-Length`: its status.
    fn status(&mut self) -> u16 {
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            let read = self.reader.read_line(&mut head).expect("head");
            assert_ne!(read, 0, "closed after {head:?}");
        }
        let length = head
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length: ")?
                    .parse()
                    .ok()
            })
            .unwrap_or_else(|| panic!("no length in {head:?}"));
        let mut body = vec![0; length];
        self.reader.read_exact(&mut body).expect("body");
        let status = head.split(' ').nth(1).and_then(|code| code.parse().ok());
        status.unwrap_or_else(|| panic!("bad head: {head:?}"))
    }

    /// Nothing more comes, and the server closes without a reset.
    fn assert_closes(&mut self) {
        let start = Instant::now();
        let mut rest = Vec::new();
        self.reader.read_to_end(&mut rest).expect("a clean end");
        assert_eq!(String::from_utf8_lossy(&rest), "");
        assert!(start.elapsed() < CLOSED, "{:?}", start.elapsed());
    }

    /// Send `bytes` every `pause` until the server has had enough.
    fn assert_stops_taking(&mut self, bytes: &[u8], pause: Duration) {
        let start = Instant::now();
        while let Ok(()) = self.stream.write_all(bytes) {
            assert!(start.elapsed() < CLOSED, "still taken");
            std::thread::sleep(pause);
        }
    }
}

/// Requests answered without their body being read.
fn early_answers() -> Vec<(&'static str, &'static str, &'static str, u16)> {
    vec![
        ("POST", TASKS, FOREIGN, 403),
        ("DELETE", "/api/projects/TCK/tasks/x", FOREIGN, 403),
        ("POST", TASKS, "Host: evil.example\r\n", 403),
        ("GET", TASKS, "Host: evil.example\r\n", 403),
        ("POST", "/api/nope", OWN, 404),
        ("POST", "/api/projects/NOPE/tasks", OWN, 404),
        ("POST", "/api/health", OWN, 405),
        ("GET", "/api/health", OWN, 200),
        // Waits for its project after the body is gone.
        ("GET", "/api/projects/TCK/streams", OWN, 200),
        ("POST", "/", OWN, 200),
    ]
}

#[test]
fn a_body_behind_its_answer_is_read_out() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    for (method, path, headers, status) in early_answers() {
        for (framing, body) in [
            ("Content-Length: 20", "twenty bytes of body"),
            ("Transfer-Encoding: chunked", "6\r\nchunks\r\n0\r\n\r\n"),
        ] {
            let context = format!("{method} {path} {headers:?} {framing}");
            let mut client = Client::connect(&server);
            let head = format!("{method} {path} HTTP/1.1\r\n{headers}{framing}\r\n\r\n");
            client.send(head.as_bytes());
            assert_eq!(client.status(), status, "{context}");
            client.send(body.as_bytes());
            let next = "GET /api/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
            client.send(next.as_bytes());
            assert_eq!(client.status(), 200, "{context}");
            client.assert_closes();
        }
    }
}

/// The same through the suite's client, which sends all before it reads
/// and takes a reset as a failure.
#[test]
fn a_large_body_does_not_cost_the_answer() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let body = vec![b'x'; 900 * 1024];
    for (method, path, headers, status) in early_answers() {
        let headers: Vec<(&str, &str)> = headers
            .lines()
            .filter_map(|line| line.split_once(": "))
            .collect();
        let reply = request_exact(server.port, method, path, &headers, Some(&body));
        assert_eq!(reply.status, status, "{method} {path} {headers:?}");
    }
}

/// A sender that never finishes is answered at once, and let go.
#[test]
fn a_body_that_never_ends_holds_nothing() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let dump = || {
        (
            dump_db_raw(&server.root),
            dump_mirror_tree(&server.root.join("docs/tasks")),
        )
    };
    let before = dump();
    let refused = |framing: &str| {
        let mut client = Client::connect(&server);
        let head = format!("POST {TASKS} HTTP/1.1\r\n{FOREIGN}{framing}\r\n\r\n");
        client.send(head.as_bytes());
        assert_eq!(client.status(), 403, "{framing}");
        client
    };
    let stalled: Vec<Client> = (0..32)
        .map(|_| {
            let mut client = refused("Content-Length: 500000");
            client.send(br#"{"title":"Planted"}"#);
            client
        })
        .collect();
    assert_eq!(http_get(server.port, "/api/health").status, 200);

    let mut trickling = refused("Content-Length: 500000");
    trickling.assert_stops_taking(b"x", Duration::from_millis(20));
    let mut trickling = refused("Transfer-Encoding: chunked");
    trickling.assert_stops_taking(b"1\r\nx\r\n", Duration::from_millis(20));
    let chunk = format!("10000\r\n{}\r\n", "x".repeat(0x10000));
    let mut endless = refused("Transfer-Encoding: chunked");
    endless.assert_stops_taking(chunk.as_bytes(), Duration::ZERO);
    for mut client in stalled {
        client.assert_closes();
    }
    // Declared too long: not read, so closed.
    refused("Content-Length: 1099511627776").assert_closes();
    assert_eq!(dump(), before);
}

/// The client holds its body back until it is asked for it: the answer
/// never asks.
#[test]
fn a_body_held_back_is_not_asked_for() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    for (method, path, headers, status) in early_answers() {
        let mut client = Client::connect(&server);
        let head = format!(
            "{method} {path} HTTP/1.1\r\n{headers}Content-Length: 20\r\nExpect: 100-continue\r\n\r\n"
        );
        client.send(head.as_bytes());
        assert_eq!(client.status(), status, "{method} {path}");
        client.assert_closes();
    }
    // An accepted write is asked, as before.
    let mut client = Client::connect(&server);
    let body = r#"{"title":"Asked for"}"#;
    let head = format!(
        "POST {TASKS} HTTP/1.1\r\n{OWN}Content-Length: {}\r\nExpect: 100-continue\r\n\r\n",
        body.len()
    );
    client.send(head.as_bytes());
    let mut asked = [0; 25];
    client.reader.read_exact(&mut asked).expect("100");
    assert_eq!(&asked, b"HTTP/1.1 100 Continue\r\n\r\n");
    client.send(body.as_bytes());
    assert_eq!(client.status(), 200);
}
