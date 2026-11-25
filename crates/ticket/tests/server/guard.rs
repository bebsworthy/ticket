//! TCK-s46e: the request boundary (SPEC §7 "Request boundary"). Every
//! request carries its own header lines here (`request_exact`: no default
//! `Host`), so each test reads as what a browser, curl or a hostile page
//! puts on the wire. The parser's own table is the unit tests in
//! `src/server/guard.rs`; this suite pins that the check stands in front
//! of every route, and that a refused write changes nothing.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::process::Stdio;
use std::time::Duration;

use crate::common;
use crate::serve::serve_to_completion;
use common::api::{dump_db_raw, dump_mirror_tree};
use common::serve::{request_exact, sigterm, write_serve_toml, Reply, ServeOpts, Server};
use common::world::World;
use common::{git, require_git};
use serde_json::json;

type Headers<'a> = &'a [(&'a str, &'a str)];

/// One of each kind of route: static, SPA deep link, global API, project
/// API, the SSE feed, and both routing misses.
const PATHS: &[&str] = &[
    "/",
    "/TCK/t/TCK-k3v9",
    "/missing.png",
    "/api/health",
    "/api/projects",
    "/api/projects/TCK",
    "/api/projects/TCK/tasks",
    "/api/projects/TCK/events",
    "/api/projects/TCK/index",
    "/api/projects/TCK/similar?q=x",
    "/TCK/docs/README.md",
    "/api/projects/TCK/docs",
    "/api/projects/TCK/docs/file?path=README.md",
    "/api/projects/TCK/docs/raw?path=README.md",
    "/api/projects/TCK/docs/comments",
    "/api/questions",
    "/api/lookup?q=x",
    "/api/events",
    "/api/nope",
    "/api",
];

fn get(server: &Server, target: &str, headers: Headers) -> Reply {
    request_exact(server.port, "GET", target, headers, None)
}

/// The refusal: the 403 envelope naming the header, and nothing else.
fn assert_refused(reply: &Reply, header: &str, context: &str) {
    assert_eq!(reply.status, 403, "{context}: {}", reply.body_str());
    assert_eq!(
        reply.header("content-type"),
        "application/json",
        "{context}"
    );
    assert_eq!(reply.header("cache-control"), "no-store", "{context}");
    assert_eq!(
        reply.header("access-control-allow-origin"),
        "",
        "{context}: never a CORS grant"
    );
    let body = reply.json();
    assert_eq!(body["ok"], json!(false), "{context}");
    assert_eq!(body["error"]["code"], json!("forbidden"), "{context}");
    assert_eq!(body["error"]["details"]["header"], json!(header));
    let message = body["error"]["message"].as_str().expect("message");
    assert!(
        message.starts_with(&format!("refused: the `{header}` header")),
        "{context}: {message}"
    );
}

#[test]
fn foreign_hosts_are_refused_on_every_route() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let port = server.port;
    let rebound = format!("evil.example:{port}");
    for path in PATHS {
        for method in ["GET", "HEAD", "OPTIONS", "POST", "DELETE"] {
            let reply = request_exact(port, method, path, &[("Host", &rebound)], None);
            if method == "HEAD" {
                assert_eq!(reply.status, 403, "HEAD {path}");
                assert!(reply.body.is_empty(), "HEAD {path}");
            } else {
                assert_refused(&reply, "Host", &format!("{method} {path}"));
            }
        }
        assert_refused(&get(&server, path, &[]), "Host", path);
    }
    let body = get(&server, "/api/health", &[("Host", &rebound)]).json();
    assert_eq!(
        body["error"]["details"],
        json!({
            "header": "Host",
            "got": [rebound],
            "accepted": ["127.0.0.1", "localhost", "[::1]"],
        })
    );
}

#[test]
fn look_alike_and_ambiguous_hosts_are_refused() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let own = format!("127.0.0.1:{}", server.port);
    let own_host = ("Host", own.as_str());
    let targets = [
        "/",
        "/api/health",
        "/api/projects/TCK",
        "/api/projects/TCK/events",
        "/api/questions",
        "/api/lookup?q=x",
        "/api/events",
    ];
    for target in targets {
        for host in [
            "",
            "localhost.evil.example",
            "127.0.0.1.evil.example",
            "localhost@evil.example",
            "127.0.0.1:80@evil.example",
            "evil@127.0.0.1",
            "evil.localhost",
            "localhost.",
            "127.0.0.1.",
            "127.0.0.2",
            "127.1",
            "0.0.0.0",
            "::1",
            "[::ffff:127.0.0.1]",
            "localhost:",
            "localhost:x",
            "localhost:65536",
            "127.0.0.1, evil.example",
        ] {
            let reply = get(&server, target, &[("Host", host)]);
            assert_refused(&reply, "Host", &format!("{target} {host:?}"));
        }
        let evil = ("Host", "evil.example");
        for headers in [
            [own_host, evil],
            [evil, own_host],
            // RFC 9112 §3.2: malformed even when both lines agree.
            [own_host, own_host],
            // A forwarding header never stands in for `Host`.
            [evil, ("X-Forwarded-Host", own.as_str())],
            [evil, ("Forwarded", "host=127.0.0.1")],
        ] {
            let reply = get(&server, target, &headers);
            assert_refused(&reply, "Host", &format!("{target} {headers:?}"));
        }
        // Absolute-form: the request target names the server too.
        for authority in ["evil.example", "localhost@evil.example", "127.0.0.1:1"] {
            let absolute = format!("http://{authority}{target}");
            assert_refused(&get(&server, &absolute, &[own_host]), "Host", &absolute);
        }
    }
    let absolute = format!("http://{own}/api/health");
    assert_eq!(get(&server, &absolute, &[own_host]).status, 200);
    // CONNECT carries an authority and no path.
    let reply = request_exact(
        server.port,
        "CONNECT",
        "evil.example:443",
        &[own_host],
        None,
    );
    assert_refused(&reply, "Host", "CONNECT");
}

#[test]
fn loopback_hosts_are_accepted_with_any_port() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    for name in ["127.0.0.1", "localhost", "LocalHost", "[::1]"] {
        let real = format!("{name}:{}", server.port);
        // 5173: the Vite dev proxy; an SSH forward picks any other.
        for host in [name, real.as_str(), &format!("{name}:5173")] {
            for path in [
                "/",
                "/TCK",
                "/api/health",
                "/api/projects/TCK/tasks",
                "/api/questions",
                "/api/lookup?q=x",
            ] {
                let reply = get(&server, path, &[("Host", host)]);
                assert_eq!(reply.status, 200, "{host} {path}: {}", reply.body_str());
            }
            for path in ["/api/projects/TCK/events", "/api/events"] {
                assert_eq!(sse_status(&server, path, host), 200, "{host} {path}");
            }
        }
    }
}

/// The status of an SSE request (the reply never ends: read one line).
fn sse_status(server: &Server, path: &str, host: &str) -> u16 {
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    let head = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
    stream.write_all(head.as_bytes()).expect("write head");
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .expect("status line");
    line.split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("bad status line: {line:?}"))
}

/// The reads are not the boundary's job beyond `Host`: without a CORS
/// grant a cross-site page cannot see the answer.
#[test]
fn origin_is_not_checked_on_reads() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let headers = [
        ("Host", "127.0.0.1"),
        ("Origin", "http://evil.example"),
        ("Sec-Fetch-Site", "cross-site"),
    ];
    for path in ["/api/projects/TCK/tasks", "/api/questions"] {
        let reply = get(&server, path, &headers);
        assert_eq!(reply.status, 200, "{path}");
        assert_eq!(reply.header("access-control-allow-origin"), "", "{path}");
    }
    let reply = request_exact(server.port, "HEAD", "/api/health", &headers, None);
    assert_eq!(reply.status, 200);
    // A preflight still finds no CORS route.
    let tasks = "/api/projects/TCK/tasks";
    let reply = request_exact(server.port, "OPTIONS", tasks, &headers, None);
    assert_eq!(reply.status, 405);
    assert_eq!(reply.header("access-control-allow-origin"), "");
}

/// A save over [`seeded`]'s document, which would succeed.
const DOC_SAVE: &[u8] = br#"{"path":"AGENTS.md","hash":"e04800e639ab3ee5a6081695707caf5110db9b845692831c362e863d91695938","content":"Planted.\n"}"#;
/// A document that could be created.
const DOC_CREATE: &[u8] = br#"{"path":"CLAUDE.md","content":"Planted.\n"}"#;
const DOC_FILE: &str = "/api/projects/TCK/docs/file";
const DOC_TEXT: &str = "# Read me\n";

/// One write of each method and body kind: `(method, path, content type,
/// body)` on ticket `id` with asset `asset`.
fn writes(id: &str, asset: &str) -> Vec<(&'static str, String, &'static str, &'static [u8])> {
    let json = "application/json";
    // No CORS preflight for a cross-site page sending this one.
    let text = "text/plain";
    let tasks = "/api/projects/TCK/tasks";
    let task = format!("{tasks}/{id}");
    vec![
        (
            "PATCH",
            task.clone(),
            json,
            br#"{"title":"Renamed"}"#.as_slice(),
        ),
        (
            "PUT",
            format!("{task}/desc"),
            json,
            br#"{"content":"new\n"}"#,
        ),
        (
            "POST",
            tasks.to_string(),
            text,
            br#"{"title":"Planted"}"#.as_slice(),
        ),
        (
            "POST",
            format!("{task}/questions"),
            text,
            br#"{"question":"Planted?"}"#,
        ),
        (
            "POST",
            format!("{task}/assets?filename=raw.bin"),
            text,
            b"\x00\xff raw \r\n\r\n bytes",
        ),
        ("POST", "/api/projects/TCK/sync".to_string(), text, b""),
        (
            "PUT",
            "/api/projects/TCK/streams".to_string(),
            text,
            b"## A\n\nnothing yet\n",
        ),
        (
            "PUT",
            format!("{task}/assets/{asset}"),
            text,
            b"planted bytes",
        ),
        ("DELETE", format!("{task}/assets/{asset}"), json, b""),
        ("DELETE", task, json, b""),
    ]
}

/// A served project with a document, one ticket and one asset; their ids.
fn seeded() -> (Server, String, String) {
    let server = Server::spawn(ServeOpts::new("TCK"));
    std::fs::write(server.root.join("AGENTS.md"), DOC_TEXT).expect("document");
    if require_git() {
        git(&server.root, &["init", "-q", "-b", "main"]);
    }
    let host = [("Host", "127.0.0.1")];
    let created = request_exact(
        server.port,
        "POST",
        "/api/projects/TCK/tasks",
        &host,
        Some(br#"{"title":"Original"}"#),
    );
    assert_eq!(created.status, 200, "{}", created.body_str());
    let id = created.json()["data"]["ticket"]["id"]
        .as_str()
        .expect("ticket id")
        .to_string();
    let upload = request_exact(
        server.port,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/assets?filename=seed.txt"),
        &host,
        Some(b"seed"),
    );
    assert_eq!(upload.status, 200, "{}", upload.body_str());
    let asset = upload.json()["data"]["asset"]["id"]
        .as_str()
        .expect("asset id")
        .to_string();
    (server, id, asset)
}

fn dump(server: &Server) -> (String, String) {
    (
        dump_db_raw(&server.root),
        dump_mirror_tree(&server.root.join("docs/tasks")),
    )
}

#[test]
fn foreign_origin_writes_are_refused_and_write_nothing() {
    let (server, id, asset) = seeded();
    let host = format!("127.0.0.1:{}", server.port);
    let own = format!("http://{host}");
    let https = format!("https://{host}");
    let same_port_other_name = format!("http://localhost:{}", server.port);
    let before = dump(&server);
    let mut all = writes(&id, &asset);
    all.push(("PUT", DOC_FILE.to_string(), "text/plain", DOC_SAVE));
    all.push(("POST", DOC_FILE.to_string(), "text/plain", DOC_CREATE));
    for (method, path, content_type, body) in all {
        for origin in [
            "http://evil.example",
            "null",
            "",
            // Another local app: same-site, not same-origin.
            "http://localhost:3000",
            "http://127.0.0.1:3000",
            "http://127.0.0.1",
            &same_port_other_name,
            &https,
            &format!("{own}.evil.example"),
            &format!("{own}/"),
        ] {
            let headers = [
                ("Host", host.as_str()),
                ("Origin", origin),
                ("Content-Type", content_type),
            ];
            let reply = request_exact(server.port, method, &path, &headers, Some(body));
            assert_refused(&reply, "Origin", &format!("{method} {path} {origin:?}"));
            assert_eq!(reply.json()["error"]["details"]["accepted"], json!([own]));
        }
        // Ambiguous: two `Origin` lines, even when one or both are ours.
        for other in ["http://evil.example", &own] {
            let headers = [
                ("Host", host.as_str()),
                ("Origin", own.as_str()),
                ("Origin", other),
            ];
            let reply = request_exact(server.port, method, &path, &headers, Some(body));
            assert_refused(&reply, "Origin", &format!("{method} {path} twice"));
        }
        // DNS rebinding: same-origin, under the page's own name.
        let rebound = format!("evil.example:{}", server.port);
        let rebound_origin = format!("http://{rebound}");
        let headers = [
            ("Host", rebound.as_str()),
            ("Origin", rebound_origin.as_str()),
        ];
        let reply = request_exact(server.port, method, &path, &headers, Some(body));
        assert_refused(&reply, "Host", &format!("{method} {path} rebound"));
    }
    let after = dump(&server);
    assert_eq!(after.0, before.0, "database");
    assert_eq!(after.1, before.1, "mirror");
    let document = || std::fs::read_to_string(server.root.join("AGENTS.md")).expect("read");
    assert_eq!(document(), DOC_TEXT);
    let planted = server.root.join("CLAUDE.md");
    assert!(!planted.exists());
    // Only the headers kept it from being written.
    if require_git() {
        let headers = [("Host", host.as_str()), ("Origin", own.as_str())];
        let reply = request_exact(server.port, "PUT", DOC_FILE, &headers, Some(DOC_SAVE));
        assert_eq!(reply.status, 200, "{}", reply.body_str());
        assert_eq!(document(), "Planted.\n");
        let reply = request_exact(server.port, "POST", DOC_FILE, &headers, Some(DOC_CREATE));
        assert_eq!(reply.status, 200, "{}", reply.body_str());
        assert!(planted.exists());
    }
}

#[test]
fn own_origin_and_originless_writes_are_accepted() {
    let (server, ..) = seeded();
    for (host, origin) in [
        // curl and scripts: no Origin.
        (format!("127.0.0.1:{}", server.port), None),
        // The SPA, under each name it can be opened by.
        (format!("127.0.0.1:{}", server.port), Some("http://")),
        (format!("localhost:{}", server.port), Some("http://")),
        (format!("[::1]:{}", server.port), Some("http://")),
        // An SSH forward, the Vite proxy; a forward from port 80.
        ("localhost:5173".to_string(), Some("http://")),
        ("localhost".to_string(), Some("http://")),
    ] {
        let origin = origin.map(|scheme| format!("{scheme}{host}"));
        let mut headers = vec![("Host", host.as_str())];
        headers.extend(origin.as_deref().map(|value| ("Origin", value)));
        let send = |method: &str, path: &str, body: &[u8]| {
            let reply = request_exact(server.port, method, path, &headers, Some(body));
            let context = format!("{method} {path} {headers:?}");
            assert_eq!(reply.status, 200, "{context}: {}", reply.body_str());
            reply
        };
        let tasks = "/api/projects/TCK/tasks";
        let created = send("POST", tasks, br#"{"title":"Mine"}"#).json();
        let id = created["data"]["ticket"]["id"].as_str().expect("id");
        let upload = send(
            "POST",
            &format!("{tasks}/{id}/assets?filename=seed.txt"),
            b"seed",
        )
        .json();
        let asset = upload["data"]["asset"]["id"].as_str().expect("asset id");
        for (method, path, _, body) in writes(id, asset) {
            send(method, &path, body);
        }
        // The raw bytes arrive untouched.
        let list = send("GET", &format!("{tasks}/{id}/assets"), b"").json();
        let raw = list["data"]["assets"]
            .as_array()
            .expect("assets")
            .iter()
            .find(|row| row["filename"] == json!("raw.bin"))
            .and_then(|row| row["id"].as_str())
            .unwrap_or_else(|| panic!("no raw.bin in {list}"))
            .to_string();
        let bytes = send("GET", &format!("{tasks}/{id}/assets/{raw}"), b"");
        assert_eq!(bytes.body, b"\x00\xff raw \r\n\r\n bytes");
    }
}

// --- `allowed_hosts` (TCK-vrm8) ----------------------------------------------------

/// The name of the tests' machine on the tests' tailnet.
const NAME: &str = "my-mac.example.ts.net";

fn listed() -> ServeOpts {
    ServeOpts::new("TCK").serve_toml("allowed_hosts = [\"My-Mac.example.ts.net\"]\n")
}

#[test]
fn a_listed_host_reads_every_route_with_any_port() {
    let server = Server::spawn(listed());
    for host in [
        NAME,
        "my-mac.example.ts.net:7878",
        "MY-MAC.Example.ts.net:443",
    ] {
        for path in PATHS {
            if path.ends_with("/events") {
                assert_eq!(sse_status(&server, path, host), 200, "{host} {path}");
                continue;
            }
            // Every route answers as it does under a loopback name.
            let reply = get(&server, path, &[("Host", host)]);
            let local = get(&server, path, &[("Host", "127.0.0.1")]);
            assert_eq!(reply.status, local.status, "{host} {path}");
            assert_ne!(reply.status, 403, "{host} {path}");
            assert_eq!(reply.header("access-control-allow-origin"), "", "{path}");
        }
    }
    // The loopback names go on working, and only 127.0.0.1 is bound.
    let reply = get(&server, "/api/health", &[("Host", "localhost")]);
    assert_eq!(reply.status, 200);
}

#[test]
fn hosts_that_are_not_listed_exactly_are_refused() {
    let server = Server::spawn(listed());
    let hosts = [
        "example.ts.net",
        "my-mac",
        "my-mac.example",
        "other.example.ts.net",
        "evil.my-mac.example.ts.net",
        "evil-my-mac.example.ts.net",
        "my-mac.example.ts.net.evil.example",
        "my-mac.example.ts.network",
        "my-mac.example.ts.net.",
        "my-mac.example.ts.net.:7878",
        "my-mac.example.ts.net:",
        "my-mac.example.ts.net:x",
        "my-mac.example.ts.net:65536",
        "my-mac.example.ts.net@evil.example",
        "evil.example@my-mac.example.ts.net",
        "my-mac.example.ts.net, evil.example",
        "my%2dmac.example.ts.net",
        "m\u{443}-mac.example.ts.net",
        "xn--m-mac-x4f.example.ts.net",
        "evil.example",
    ];
    for target in ["/", "/api/projects/TCK/tasks", "/api/events"] {
        for host in hosts {
            let reply = get(&server, target, &[("Host", host)]);
            assert_refused(&reply, "Host", &format!("{target} {host:?}"));
            // The refusal tells the page neither the names nor their number.
            let body = reply.json();
            assert_eq!(
                body["error"]["details"]["accepted"],
                json!(["127.0.0.1", "localhost", "[::1]"])
            );
            let message = body["error"]["message"].as_str().expect("message");
            assert!(message.contains("serve.toml"), "{message}");
            assert_eq!(message.matches(NAME).count(), host.matches(NAME).count());
        }
        let own = ("Host", NAME);
        for headers in [
            [own, own],
            [own, ("Host", "127.0.0.1")],
            [("Host", "127.0.0.1"), own],
            [("Host", "evil.example"), own],
            [("Host", "evil.example"), ("X-Forwarded-Host", NAME)],
            [
                ("Host", "evil.example"),
                ("Forwarded", "host=my-mac.example.ts.net"),
            ],
        ] {
            let reply = get(&server, target, &headers);
            assert_refused(&reply, "Host", &format!("{target} {headers:?}"));
        }
        let absolute = format!("http://evil.example{target}");
        assert_refused(&get(&server, &absolute, &[own]), "Host", &absolute);
    }
}

#[test]
fn a_listed_host_takes_writes_of_its_own_http_and_https_origin() {
    let server = Server::spawn(listed());
    let tasks = "/api/projects/TCK/tasks";
    for (host, origin) in [
        // `tailscale serve --http=7878`
        (
            "my-mac.example.ts.net:7878",
            Some("http://my-mac.example.ts.net:7878"),
        ),
        // `--http=80`, `--https=443`, `--https=8443`
        (NAME, Some("http://my-mac.example.ts.net")),
        (NAME, Some("https://my-mac.example.ts.net")),
        (
            "my-mac.example.ts.net:8443",
            Some("https://my-mac.example.ts.net:8443"),
        ),
        (
            "my-mac.example.ts.net:443",
            Some("https://my-mac.example.ts.net"),
        ),
        (NAME, None),
    ] {
        let mut headers = vec![
            ("Host", host),
            // What a TLS-ending proxy adds says nothing here.
            ("X-Forwarded-Proto", "https"),
        ];
        headers.extend(origin.map(|origin| ("Origin", origin)));
        let send = |method: &str, path: &str, body: &[u8]| {
            let reply = request_exact(server.port, method, path, &headers, Some(body));
            let context = format!("{method} {path} {headers:?}");
            assert_eq!(reply.status, 200, "{context}: {}", reply.body_str());
            reply
        };
        let created = send("POST", tasks, br#"{"title":"Mine"}"#).json();
        let id = created["data"]["ticket"]["id"].as_str().expect("id");
        let upload = send(
            "POST",
            &format!("{tasks}/{id}/assets?filename=seed.txt"),
            b"seed",
        );
        let upload = upload.json();
        let asset = upload["data"]["asset"]["id"].as_str().expect("asset id");
        for (method, path, _, body) in writes(id, asset) {
            send(method, &path, body);
        }
    }
}

#[test]
fn a_listed_host_refuses_every_other_origin_and_writes_nothing() {
    let server = Server::spawn(listed());
    let tasks = "/api/projects/TCK/tasks";
    let before = dump(&server);
    let post = |headers: Headers| {
        request_exact(
            server.port,
            "POST",
            tasks,
            headers,
            Some(br#"{"title":"Planted"}"#),
        )
    };
    for (host, origins) in [
        (
            "my-mac.example.ts.net:7878",
            [
                "http://evil.example",
                "null",
                "",
                "http://localhost:7878",
                "http://my-mac.example.ts.net",
                "https://my-mac.example.ts.net",
                "http://my-mac.example.ts.net:3000",
                "https://my-mac.example.ts.net:7878/",
                "https://evil.my-mac.example.ts.net:7878",
                "https://my-mac.example.ts.net.evil.example:7878",
                "https://my-mac.example.ts.net.:7878",
            ],
        ),
        (
            NAME,
            [
                "https://evil.example",
                "null",
                "",
                "https://localhost",
                "http://my-mac.example.ts.net:443",
                "https://my-mac.example.ts.net:80",
                "http://my-mac.example.ts.net:3000",
                "https://my-mac.example.ts.net/",
                "https://evil.my-mac.example.ts.net",
                "https://my-mac.example.ts.net@evil.example",
                "https://my-mac.example.ts.net.",
            ],
        ),
    ] {
        for origin in origins {
            let reply = post(&[("Host", host), ("Origin", origin)]);
            assert_refused(&reply, "Origin", &format!("{host} {origin:?}"));
            let own = [format!("http://{host}"), format!("https://{host}")];
            assert_eq!(reply.json()["error"]["details"]["accepted"], json!(own));
        }
        let own = ("Origin", format!("http://{host}"));
        let twice = [("Host", host), (own.0, &*own.1), (own.0, &*own.1)];
        assert_refused(&post(&twice), "Origin", host);
    }
    // A listed name opens nothing under the loopback names.
    let host = format!("127.0.0.1:{}", server.port);
    for origin in [format!("https://{host}"), format!("https://{NAME}")] {
        let reply = post(&[("Host", &host), ("Origin", &origin)]);
        assert_refused(&reply, "Origin", &origin);
    }
    // DNS rebinding.
    let rebound = [("Host", "evil.example"), ("Origin", "http://evil.example")];
    assert_refused(&post(&rebound), "Host", "rebound");
    assert_eq!(dump(&server), before);
}

/// What a project brings along adds no name: not its own files, not the
/// directory the server starts in.
#[test]
fn only_the_home_directory_lists_hosts() {
    let mut server = Server::spawn(ServeOpts::new("TCK"));
    let text = format!("allowed_hosts = [\"{NAME}\"]\n");
    write_serve_toml(&server.root, &text);
    for path in [".ticket/serve.toml", "serve.toml"] {
        std::fs::write(server.root.join(path), &text).expect("planted");
    }
    let config = server.root.join(".ticket/config.toml");
    let own = std::fs::read_to_string(&config).expect("config");
    std::fs::write(&config, format!("{text}{own}")).expect("planted");
    let registry = std::fs::read_to_string(&server.registry_file).expect("registry");
    std::fs::write(&server.registry_file, format!("{text}{registry}")).expect("planted");
    server.restart();
    let reply = get(&server, "/api/health", &[("Host", NAME)]);
    assert_refused(&reply, "Host", "planted");
}

/// Every startup line of a server with this `serve.toml`.
fn startup_lines(serve_toml: Option<&str>) -> Vec<String> {
    let world = World::new();
    if let Some(text) = serve_toml {
        write_serve_toml(&world.home(), text);
    }
    let project = world.dir("project");
    world.cli(&project).run(["init", "TCK"]).ok();
    let spa = world.dir("spa");
    std::fs::write(spa.join("index.html"), "<html>spa</html>").expect("spa index");
    let mut child = world
        .ticket()
        .env("TICKET_SPA_DIR", &spa)
        .current_dir(&project)
        .args(["serve", "--port", "0", "--no-open"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve");
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr"));
    let mut first = String::new();
    stderr.read_line(&mut first).expect("startup line");
    let port = first
        .trim()
        .rsplit(':')
        .next()
        .and_then(|tail| tail.parse().ok());
    let port: u16 = port.unwrap_or_else(|| panic!("no port in {first:?}"));
    // Answering means the startup lines are all out.
    let reply = request_exact(port, "GET", "/api/health", &[("Host", "127.0.0.1")], None);
    assert_eq!(reply.status, 200);
    sigterm(&child);
    let rest: Vec<String> = stderr.lines().map(|line| line.expect("line")).collect();
    child.wait().expect("wait");
    let url = format!("ticket serve · TCK · http://127.0.0.1:{port}");
    assert_eq!(first.trim_end(), url, "the bound address never changes");
    rest
}

#[test]
fn startup_names_the_listed_hosts_and_what_they_open() {
    let plain = startup_lines(None);
    assert!(
        !plain.iter().any(|line| line.contains("warning:")),
        "{plain:?}"
    );
    for unset in ["", "allowed_hosts = []\n", "# allowed_hosts = [\"x\"]\n"] {
        assert_eq!(startup_lines(Some(unset)), plain, "{unset:?}");
    }
    let listed = startup_lines(Some(
        "allowed_hosts = [\"My-Mac.example.ts.net\", \"b.example\"]",
    ));
    assert_eq!(listed[0], plain[0]);
    assert_eq!(
        listed[1],
        "warning: also answering to `my-mac.example.ts.net`, `b.example` (`allowed_hosts` in \
         ~/.config/ticket/serve.toml) — there is no login: anyone who can reach these names can \
         read and change every registered project, and the markdown files in it that agents \
         follow (AGENTS.md, CLAUDE.md)"
    );
    assert_eq!(listed[2..], plain[1..]);
}

#[test]
fn serve_refuses_to_start_on_a_setting_it_cannot_read() {
    let world = World::new();
    let project = world.dir("project");
    world.cli(&project).run(["init", "TCK"]).ok();
    let refused = |text: &str| {
        write_serve_toml(&world.home(), text);
        let args = ["--port", "0", "--no-open"];
        let (code, stderr) = serve_to_completion(&world, None, &project, &args);
        assert_eq!(code, 1, "{text:?}: {stderr}");
        assert!(!stderr.contains("ticket serve ·"), "{text:?}: {stderr}");
        assert!(stderr.contains("serve.toml"), "{text:?}: {stderr}");
        stderr
    };
    for entry in [
        "",
        "*",
        "*.example.ts.net",
        "http://b.example",
        "b.example:80",
        "10.0.0.1",
    ] {
        // One good name does not carry a bad one.
        let stderr = refused(&format!("allowed_hosts = [\"{NAME}\", \"{entry}\"]"));
        assert!(
            stderr.contains(&format!("\"{entry}\"")),
            "{entry:?}: {stderr}"
        );
    }
    refused("allowed_hosts = \"my-mac.example.ts.net\"");
    refused("allow_hosts = [\"my-mac.example.ts.net\"]");
    refused("allowed_hosts = [");
}
