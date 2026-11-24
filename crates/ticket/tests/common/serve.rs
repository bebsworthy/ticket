//! TCK-96sw: the one `ticket serve` spawner and the one HTTP client.
//!
//! [`Server::spawn`] builds a fresh [`World`], inits the primary project
//! (plus any extra registered projects), writes the SPA fixture and
//! starts `ticket serve --port 0` (ephemeral, parallel-safe) through
//! [`World::ticket`] — the hermetic env is TCK-46ek's, owned by
//! `common/world.rs`; this module only adds `$TICKET_SPA_DIR`, the
//! optional models dir and the suite's explicit opt-ins. The port is
//! parsed from the startup line, whose `ticket serve · <CODE> ·
//! http://127.0.0.1:` shape (loopback host) is asserted here.
//!
//! [`ServeProcess::start`] is the lower layer for suites whose project
//! already lives in a world they own (`similar.rs`'s seeded sandbox).
//!
//! The client speaks plain HTTP/1.1 over a fresh `Connection: close`
//! socket per request (the reply ends at EOF; no client dependency).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::world::World;

/// The server's graceful-drain deadline (`SHUTDOWN_DEADLINE` in
/// `src/server/mod.rs`, private there). Correctness tests wait this plus
/// slack for an exit; the precise budget is the perf leg's.
pub const SHUTDOWN_DEADLINE: Duration = Duration::from_secs(2);

/// The SPA tree the server is pointed at (`$TICKET_SPA_DIR`).
#[derive(Clone)]
pub enum Spa {
    /// No `$TICKET_SPA_DIR` at all: the binary's own embedded SPA (debug:
    /// the dist on disk, or the placeholder when it was never built).
    Embedded,
    /// A one-file `<html>spa</html>` index (the API suites' default).
    Stub,
    /// The repo's built `crates/ticket/spa/dist` (the artifact under test
    /// in `tests/server/spa.rs`); panics with a fix hint when unbuilt.
    Dist,
    /// These `(relative path, contents)` files, written into the world
    /// (subdirectories created as needed).
    Files(Vec<(String, String)>),
}

/// What [`Server::spawn`] builds and how it starts the process.
#[derive(Clone)]
pub struct ServeOpts {
    /// The primary (served) project's shortcode, as the startup line names
    /// it (`all` for a [`ServeProcess`] outside any project, TCK-ej25).
    pub shortcode: String,
    /// Further projects in the same registry: `(shortcode, world dir)`.
    pub extra_projects: Vec<(String, String)>,
    /// Extra environment for the server process (test hooks, actor).
    pub env: Vec<(String, String)>,
    pub spa: Spa,
    /// `$TICKET_EMBED_MODELS_DIR` override (default: the world's).
    pub models: Option<PathBuf>,
    /// The world's `~/.config/ticket/serve.toml` (TCK-vrm8).
    pub serve_toml: Option<String>,
    /// Extra `serve` arguments after `--port 0`.
    pub args: Vec<String>,
    /// Run the browser opener (`false` passes `--no-open`).
    pub open: bool,
}

impl ServeOpts {
    pub fn new(shortcode: &str) -> ServeOpts {
        ServeOpts {
            shortcode: shortcode.to_string(),
            extra_projects: Vec::new(),
            env: Vec::new(),
            spa: Spa::Stub,
            models: None,
            serve_toml: None,
            args: Vec::new(),
            open: false,
        }
    }

    /// Register another project `shortcode` in the world dir `dir`.
    pub fn project(mut self, shortcode: &str, dir: &str) -> ServeOpts {
        self.extra_projects
            .push((shortcode.to_string(), dir.to_string()));
        self
    }

    pub fn env(mut self, key: &str, value: &str) -> ServeOpts {
        self.env.push((key.to_string(), value.to_string()));
        self
    }

    pub fn spa(mut self, spa: Spa) -> ServeOpts {
        self.spa = spa;
        self
    }

    pub fn models(mut self, dir: &Path) -> ServeOpts {
        self.models = Some(dir.to_path_buf());
        self
    }

    /// Write `text` to the world's `~/.config/ticket/serve.toml`.
    pub fn serve_toml(mut self, text: &str) -> ServeOpts {
        self.serve_toml = Some(text.to_string());
        self
    }

    pub fn arg(mut self, arg: &str) -> ServeOpts {
        self.args.push(arg.to_string());
        self
    }

    /// Let the browser opener run (the `$TICKET_BROWSER` recorder tests).
    pub fn open(mut self) -> ServeOpts {
        self.open = true;
        self
    }
}

/// A running `ticket serve` on an existing project in a world the caller
/// owns (which must outlive it). `Drop` hard-kills the child.
pub struct ServeProcess {
    pub port: u16,
    /// Startup line 2: `registry: …`.
    pub registry_line: String,
    pub child: Child,
    _stderr: BufReader<ChildStderr>,
}

impl ServeProcess {
    /// Start `ticket serve` in `project` (inside `world`) serving `spa`.
    pub fn start(world: &World, project: &Path, spa: &Path, opts: &ServeOpts) -> ServeProcess {
        let mut command = world.ticket();
        if !matches!(opts.spa, Spa::Embedded) {
            command.env("TICKET_SPA_DIR", spa);
        }
        command.current_dir(project).args(["serve", "--port", "0"]);
        if !opts.open {
            command.arg("--no-open");
        }
        command.args(&opts.args);
        if let Some(models) = &opts.models {
            command.env("TICKET_EMBED_MODELS_DIR", models);
        }
        for (key, value) in &opts.env {
            command.env(key, value);
        }
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().expect("spawn ticket serve");
        let stderr = child.stderr.take().expect("piped stderr");
        let mut reader = BufReader::new(stderr);

        // Line 1: `ticket serve · <CODE> · http://127.0.0.1:<port>`.
        // Line 2: the registry summary.
        let mut startup = String::new();
        reader.read_line(&mut startup).expect("startup line");
        assert!(
            startup.contains(&format!(
                "ticket serve · {} · http://127.0.0.1:",
                opts.shortcode
            )),
            "bad startup line: {startup:?}"
        );
        let port: u16 = startup
            .rsplit(':')
            .next()
            .and_then(|tail| tail.trim().parse().ok())
            .unwrap_or_else(|| panic!("no port in startup line: {startup:?}"));
        let mut registry_line = String::new();
        reader.read_line(&mut registry_line).expect("registry line");
        assert!(
            registry_line.starts_with("registry: "),
            "bad registry line: {registry_line:?}"
        );
        ServeProcess {
            port,
            registry_line,
            child,
            _stderr: reader,
        }
    }

    pub fn sigterm(&self) {
        sigterm(&self.child);
    }

    pub fn wait_within(&mut self, limit: Duration) -> i32 {
        wait_within(&mut self.child, limit)
    }
}

impl Drop for ServeProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A running `ticket serve` in its own fresh [`World`]: the primary
/// project at [`Server::root`], extra projects at
/// [`Server::extra_roots`] (in [`ServeOpts::extra_projects`] order).
/// Fields drop in order: the process is reaped before the world goes.
pub struct Server {
    pub port: u16,
    pub root: PathBuf,
    pub registry_file: PathBuf,
    pub extra_roots: Vec<PathBuf>,
    pub spa_dir: PathBuf,
    process: ServeProcess,
    opts: ServeOpts,
    pub world: World,
}

impl Server {
    pub fn spawn(opts: ServeOpts) -> Server {
        let world = World::new();
        let root = world.dir("project");
        let spa_dir = match &opts.spa {
            // Unused (no `$TICKET_SPA_DIR` is set), but `restart` keeps one.
            Spa::Embedded => world.dir("spa"),
            Spa::Stub => {
                let dir = world.dir("spa");
                std::fs::write(dir.join("index.html"), "<html>spa</html>").expect("spa index");
                dir
            }
            Spa::Dist => {
                let dist = Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("spa")
                    .join("dist");
                assert!(
                    dist.join("index.html").is_file(),
                    "no SPA build output in {} — run `just spa` (CI: the spa job builds \
                     before cargo test)",
                    dist.display()
                );
                dist
            }
            Spa::Files(files) => {
                let dir = world.dir("spa");
                for (name, contents) in files {
                    let path = dir.join(name);
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent).expect("spa subdir");
                    }
                    std::fs::write(path, contents).expect("spa file");
                }
                dir
            }
        };
        if let Some(text) = &opts.serve_toml {
            write_serve_toml(&world.home(), text);
        }
        init(&world, &root, &opts.shortcode);
        let extra_roots = opts
            .extra_projects
            .iter()
            .map(|(code, dir)| {
                let extra = world.dir(dir);
                init(&world, &extra, code);
                extra
            })
            .collect();
        let process = ServeProcess::start(&world, &root, &spa_dir, &opts);
        Server {
            port: process.port,
            root,
            registry_file: world.registry_path(),
            extra_roots,
            spa_dir,
            process,
            opts,
            world,
        }
    }

    /// A fresh `ticket serve` generation over the SAME world, registry,
    /// project and SPA dirs (a new process: fresh event hub, empty ring,
    /// persistent `counters`). The previous process is killed if it is
    /// still running; `port` moves to the new listener.
    pub fn restart(&mut self) {
        let _ = self.process.child.kill();
        let _ = self.process.child.wait();
        self.process = ServeProcess::start(&self.world, &self.root, &self.spa_dir, &self.opts);
        self.port = self.process.port;
    }

    pub fn child(&mut self) -> &mut Child {
        &mut self.process.child
    }

    pub fn sigterm(&self) {
        self.process.sigterm();
    }

    pub fn wait_within(&mut self, limit: Duration) -> i32 {
        self.process.wait_within(limit)
    }
}

/// `<home>/.config/ticket/serve.toml`.
pub fn write_serve_toml(home: &Path, text: &str) {
    let dir = home.join(".config").join("ticket");
    std::fs::create_dir_all(&dir).expect("config dir");
    std::fs::write(dir.join("serve.toml"), text).expect("serve.toml");
}

fn init(world: &World, project: &Path, shortcode: &str) {
    world.cli(project).run(["init", shortcode]).ok();
}

/// `kill -TERM <pid>` (unix): the graceful shutdown path.
pub fn sigterm(child: &Child) {
    let ok = Command::new("kill")
        .args(["-s", "TERM", &child.id().to_string()])
        .status()
        .expect("spawn kill");
    assert!(ok.success(), "kill -TERM failed");
}

/// Wait for `child` to exit (its code; -1 for a signal), panicking past
/// `limit`.
pub fn wait_within(child: &mut Child, limit: Duration) -> i32 {
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait().expect("try_wait") {
            Some(status) => return status.code().unwrap_or(-1),
            None if Instant::now() > deadline => panic!("server did not exit within {limit:?}"),
            // Sub-second poll for the exit, bounded by `limit`.
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

// --- minimal HTTP client -----------------------------------------------------------

/// One parsed HTTP reply.
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .unwrap_or_default()
    }

    pub fn body_str(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("json body")
    }
}

/// `GET path` with no extra headers.
pub fn http_get(port: u16, path: &str) -> Reply {
    request(port, "GET", path, &[], None)
}

/// One request over a fresh connection (`Connection: close` — the reply
/// ends at EOF). `body` is sent verbatim with a Content-Length.
pub fn request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Reply {
    request_bytes(port, method, path, headers, body.map(str::as_bytes))
}

/// The binary-body twin (TCK-0087: asset uploads post raw bytes).
pub fn request_bytes(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Reply {
    let mut lines = vec![("Host", "127.0.0.1")];
    lines.extend_from_slice(headers);
    request_exact(port, method, path, &lines, body)
}

/// [`request_bytes`] with exactly these headers: no default `Host`
/// (TCK-s46e, the request-boundary tests).
pub fn request_exact(
    port: u16,
    method: &str,
    target: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Reply {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("read timeout");
    let body_bytes = body.unwrap_or_default();
    let mut head = format!("{method} {target} HTTP/1.1\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    ));
    stream.write_all(head.as_bytes()).expect("write head");
    stream.write_all(body_bytes).expect("write body");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read reply");
    parse_reply(&raw)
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
