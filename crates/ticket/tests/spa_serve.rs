//! TCK-0023 serve-level smoke: the COMMITTED build output in
//! `crates/ticket/spa/dist/` (what `npm run build` emits and the repo
//! checks in — the node-free `cargo build` story) served by the real
//! binary: `/` and a deep-link route return the SPA index (history
//! fallback, `no-cache`), the hashed asset carries the immutable cache
//! header, and the TCK-0019 placeholder is gone.
//!
//! Unlike `serve.rs` (hermetic tempdir SPAs), this test deliberately
//! serves the REPO's `spa/dist` via `$TICKET_SPA_DIR` — the artifact is
//! the thing under test. The project/registry stay hermetic (tempdirs).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use tempfile::{tempdir, TempDir};

const BIN: &str = env!("CARGO_BIN_EXE_ticket");

/// The repo's committed SPA build output (the rust-embed folder contents).
fn dist_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("spa")
        .join("dist")
}

struct Serve {
    child: Child,
    port: u16,
    _project: TempDir,
    _registry: TempDir,
}

impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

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

/// Spawn `ticket serve --port 0 --no-open` on a tempdir project, serving
/// the repo's real `spa/dist`. Panics upfront (with a fix hint) when the
/// SPA was never built — same contract as the justfile/CI ordering.
fn spawn_serve() -> Serve {
    let dist = dist_dir();
    assert!(
        dist.join("index.html").is_file(),
        "no SPA build output in {} — run `npm run build` in spa/ (CI: the spa job builds before cargo test)",
        dist.display()
    );

    let registry = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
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
    .env("TICKET_SPA_DIR", &dist)
    .current_dir(&project)
    .args(["serve", "--port", "0", "--no-open"])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .expect("spawn ticket serve");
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

    Serve {
        child,
        port,
        _project: project,
        _registry: registry,
    }
}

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
}

fn http_get(port: u16, path: &str) -> Reply {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )
    .expect("write request");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read reply");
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

/// All file names directly under `dist/assets/` (unsorted).
fn asset_names(assets: &Path) -> Vec<String> {
    std::fs::read_dir(assets)
        .expect("read dist/assets")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

/// The hashed entry chunk under `dist/assets/` (name changes per build).
fn hashed_entry(dist: &Path) -> String {
    let mut names: Vec<String> = asset_names(&dist.join("assets"))
        .into_iter()
        .filter(|name| name.starts_with("index-"))
        .collect();
    names.sort();
    assert!(
        !names.is_empty(),
        "no hashed chunks in {} — the SPA build is incomplete",
        dist.join("assets").display()
    );
    let js: Vec<&String> = names.iter().filter(|n| n.ends_with(".js")).collect();
    let name = js.first().copied().unwrap_or(names.first().unwrap());
    format!("assets/{name}")
}

#[test]
fn root_serves_the_real_spa_index_not_the_placeholder() {
    let server = spawn_serve();
    let reply = http_get(server.port, "/");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "text/html");
    assert_eq!(reply.header("cache-control"), "public, max-age=300");
    let body = reply.body_str();
    // The real vite shell (TCK-0023), never the TCK-0019 placeholder.
    assert!(body.contains("id=\"app\""), "no mount point in: {body}");
    assert!(
        !body.contains("SPA lands in TCK-0023"),
        "placeholder still served: {body}"
    );
    assert!(
        body.contains("assets/index-"),
        "no hashed entry chunk referenced: {body}"
    );
}

#[test]
fn deep_link_routes_serve_the_spa_shell_with_no_cache() {
    let server = spawn_serve();
    for path in ["/TCK", "/TCK/t/TCK-0001", "/TCK/themes", "/TCK/q"] {
        let reply = http_get(server.port, path);
        assert_eq!(reply.status, 200, "{path}");
        assert!(
            reply.body_str().contains("id=\"app\""),
            "{path}: not the SPA index"
        );
        assert_eq!(reply.header("cache-control"), "no-cache", "{path}");
    }
}

#[test]
fn hashed_assets_are_served_immutable() {
    let dist = dist_dir();
    let entry = hashed_entry(&dist);
    let server = spawn_serve();
    let reply = http_get(server.port, &format!("/{entry}"));
    assert_eq!(reply.status, 200, "{entry}");
    assert_eq!(reply.header("content-type"), "text/javascript");
    assert_eq!(
        reply.header("cache-control"),
        "public, max-age=31536000, immutable"
    );
    let on_disk = std::fs::read(dist.join(&entry)).expect("chunk on disk");
    assert_eq!(
        reply.body, on_disk,
        "served bytes must equal the build output"
    );
    // Sanity: it is the real bundle (Svelte runtime marker), not a stub.
    assert!(reply.body.len() > 50_000, "suspiciously small bundle");
}

#[test]
fn the_built_stylesheet_is_served() {
    let dist = dist_dir();
    let mut names: Vec<String> = asset_names(&dist.join("assets"))
        .into_iter()
        .filter(|name| name.ends_with(".css"))
        .collect();
    names.sort();
    let css = names.first().expect("a css chunk").clone();
    let server = spawn_serve();
    let reply = http_get(server.port, &format!("/assets/{css}"));
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "text/css");
    assert!(
        reply.body_str().contains("--tk-status-doing"),
        "design tokens missing from the built css"
    );
}
