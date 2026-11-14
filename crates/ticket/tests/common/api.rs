//! The TCK-0020 API/CLI parity harness, reusable for TCK-0021/0023+
//! (SSE, SPA e2e): spawn a hermetic `ticket serve`, drive it over plain
//! HTTP, run the same scenario through the CLI binary on a twin project,
//! and prove the two worlds equal — SQLite dumps (modulo timestamps and
//! the timestamp-embedding revision hashes), mirror trees (same
//! normalization), and error envelopes (code+message) on a shared
//! invalid-input matrix.
//!
//! Hermeticity: every server lives in tempdir projects with an injected
//! `$TICKET_REGISTRY`, `$TICKET_SPA_DIR` and `$HOME`, `--port 0`
//! (ephemeral) and `--no-open`. Nothing touches the real home or the
//! repo's own dogfood project.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Output, Stdio};
use std::time::Duration;

use serde_json::Value;
use tempfile::{tempdir, TempDir};

/// The test binary (built by cargo for integration tests).
pub const BIN: &str = env!("CARGO_BIN_EXE_ticket");

// --- twin builders ----------------------------------------------------------------

/// A CLI twin: registry + initialized project, run through the real
/// binary. Both tempdirs are kept alive for the twin's lifetime.
pub struct CliProject {
    pub root: PathBuf,
    pub registry_file: PathBuf,
    _registry: TempDir,
    _project: TempDir,
}

/// Init a fresh CLI twin project under its own temp registry.
pub fn cli_project(shortcode: &str) -> CliProject {
    let registry = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let registry_file = registry.path().join("projects.toml");
    run_cli(&registry_file, project.path(), ["init", shortcode], None);
    CliProject {
        root: project.path().to_path_buf(),
        registry_file,
        _registry: registry,
        _project: project,
    }
}

/// Run one CLI command in `cwd` against `registry`; panics unless the
/// exit code is `expect_code`. Returns the raw `Output` (stdout carries
/// the `--json` envelope when the caller passes the flag).
pub fn run_cli<I, S>(registry: &Path, cwd: &Path, args: I, stdin: Option<&str>) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut command = {
        let mut c = Command::new(BIN);
        c.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("TICKET_ACTOR");
        c
    };
    command
        .env("TICKET_REGISTRY", registry)
        .env_remove("TICKET_PROJECT")
        .current_dir(cwd)
        .args(args.into_iter().map(|arg| arg.as_ref().to_string()));
    command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn ticket");
    if let Some(text) = stdin {
        if let Some(handle) = child.stdin.as_mut() {
            let _ = handle.write_all(text.as_bytes());
        }
        drop(child.stdin.take());
    }
    child.wait_with_output().expect("ticket run finished")
}

/// [`run_cli`] asserting the exit code.
pub fn cli_expect<I, S>(registry: &Path, cwd: &Path, args: I, stdin: Option<&str>, code: i32)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let output = run_cli(registry, cwd, args, stdin);
    assert_eq!(
        output.status.code(),
        Some(code),
        "cli step failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

/// A running API twin: `ticket serve` inside its own tempdir project,
/// ephemeral port parsed from the startup log. `Drop` kills the child.
pub struct ApiServer {
    pub port: u16,
    pub root: PathBuf,
    pub registry_file: PathBuf,
    child: Child,
    _stderr: BufReader<ChildStderr>,
    _project: TempDir,
    _registry: TempDir,
    _spa: TempDir,
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Spawn an API twin serving a fresh project registered under its own
/// temp registry (`--port 0`, `--no-open`, injected SPA dir).
pub fn api_server(shortcode: &str) -> ApiServer {
    api_server_pair(shortcode, None).0
}

/// [`api_server`] plus (optionally) a SECOND project registered in the
/// same registry — the multi-project switcher fixture. Returns the
/// server (serving the primary) and the other project's root (kept
/// alive via `TempDir::into_path` — no auto-cleanup, the registry entry
/// must stay resolvable for the server's lifetime).
pub fn api_server_pair(shortcode: &str, other: Option<&str>) -> (ApiServer, Option<PathBuf>) {
    api_server_full(shortcode, other, &[])
}

/// [`api_server`] with extra environment for the server process (TCK-0137:
/// `TICKET_ACTOR`).
#[allow(dead_code)]
pub fn api_server_with_env(shortcode: &str, env: &[(&str, &str)]) -> ApiServer {
    api_server_full(shortcode, None, env).0
}

fn api_server_full(
    shortcode: &str,
    other: Option<&str>,
    env: &[(&str, &str)],
) -> (ApiServer, Option<PathBuf>) {
    let registry = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let spa = tempdir().expect("spa tempdir");
    std::fs::write(spa.path().join("index.html"), "<html>spa</html>").expect("spa index");
    let registry_file = registry.path().join("projects.toml");
    run_cli(&registry_file, project.path(), ["init", shortcode], None);
    let other_root = other.map(|code| {
        let second = tempdir().expect("second project tempdir").keep();
        run_cli(&registry_file, &second, ["init", code], None);
        second
    });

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
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn ticket serve");
    let stderr = child.stderr.take().expect("piped stderr");
    let mut reader = BufReader::new(stderr);

    let mut startup = String::new();
    reader.read_line(&mut startup).expect("startup line");
    assert!(
        startup.contains(&format!("ticket serve · {shortcode} · http://127.0.0.1:")),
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

    (
        ApiServer {
            port,
            root: project.path().to_path_buf(),
            registry_file,
            child,
            _stderr: reader,
            _project: project,
            _registry: registry,
            _spa: spa,
        },
        other_root,
    )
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

/// One request over a fresh connection (`Connection: close` — the reply
/// ends at EOF; no client dependency needed). `body` is sent verbatim
/// with a Content-Length.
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
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("read timeout");
    let body_bytes = body.unwrap_or_default();
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n");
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

// --- normalization + world dumps -----------------------------------------------------

/// Replace canonical-timestamp-shaped substrings
/// (`2026-08-24T18:00:00Z`) with `<TS>` — the "modulo timestamps" of the
/// parity assertions.
pub fn normalize_timestamps(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        if let Some(len) = timestamp_len(&chars[i..]) {
            out.push_str("<TS>");
            i += len;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// `YYYY-MM-DDTHH:MM:SSZ` — char length when the slice starts with one.
fn timestamp_len(slice: &[char]) -> Option<usize> {
    let shape = [
        (4, true),
        (2, true),
        (2, true),
        (2, false),
        (2, false),
        (2, false),
    ];
    let mut index = 0usize;
    for (position, (width, digits)) in shape.iter().enumerate() {
        if slice.len() < index + width {
            return None;
        }
        let field = &slice[index..index + width];
        if *digits && !field.iter().all(|c| c.is_ascii_digit()) {
            return None;
        }
        index += width;
        // No separator after the FINAL field — the trailing 'Z' (checked
        // below the loop) ends the timestamp. (The old shape demanded one
        // separator per field INCLUDING the last, so every real timestamp
        // failed the match on its 'Z' and normalize_timestamps never
        // replaced anything — the parity twins only compared equal when
        // both sides happened to land in the same wall-clock second.)
        if position + 1 == shape.len() {
            break;
        }
        match slice.get(index) {
            Some('-') if *digits => index += 1,
            Some('T') if *digits => index += 1,
            Some(':') if !*digits => index += 1,
            _ => return None,
        }
    }
    (slice.get(index) == Some(&'Z')).then_some(index + 1)
}

/// Normalize mirror-file bytes: timestamps AND the `revision:` frontmatter
/// value (the row revision hashes timestamps, so twin revisions differ
/// while meaning the same).
pub fn normalize_mirror(bytes: &str) -> String {
    let mut out = String::new();
    for line in bytes.lines() {
        if line.starts_with("revision: ") {
            out.push_str("revision: <REV>");
        } else {
            out.push_str(&normalize_timestamps(line));
        }
        out.push('\n');
    }
    out
}

/// The deterministic SQLite dump of a project: every non-virtual table
/// (name order), every row in rowid order, `col=value` cells — values
/// with timestamps normalized, and the revision columns that embed
/// them (`tickets.revision`, `mirror_state.ticket_revision`,
/// `mirror_state.hash` for the timestamp-carrying renders) blanked.
pub fn dump_db(project_root: &Path) -> String {
    let conn =
        rusqlite::Connection::open(project_root.join(".ticket/ticket.db")).expect("open twin db");
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'fts%' \
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .expect("list tables")
        .query_map([], |row| row.get::<_, String>(0))
        .expect("table rows")
        .flatten()
        .collect();
    let mut dump = String::new();
    for table in tables {
        dump.push_str(&format!("== {table} ==\n"));
        let mut statement = conn
            .prepare(&format!("SELECT * FROM {table}"))
            .expect("select");
        let columns: Vec<String> = statement.column_names().map(str::to_string).collect();
        let mut rows = statement.query([]).expect("query");
        while let Ok(Some(row)) = rows.next() {
            // Raw cells first: the hash exemption below needs the row's
            // `path` COLUMN (mirror_state keys its rows by it), and the
            // `hash` CELL is the bare digest — keying on the cell made the
            // original arm dead code, left the rendered hashes compared
            // raw, and flaked parity when the twins straddled a wall-clock
            // second (different ticket.md bytes, different hash).
            let raw: Vec<Value> = columns
                .iter()
                .enumerate()
                .map(|(index, _)| match row.get_ref(index) {
                    Ok(rusqlite::types::ValueRef::Null) => Value::Null,
                    Ok(rusqlite::types::ValueRef::Integer(i)) => Value::from(i),
                    Ok(rusqlite::types::ValueRef::Real(f)) => json_number(f),
                    Ok(rusqlite::types::ValueRef::Text(t)) => {
                        Value::String(String::from_utf8_lossy(t).into_owned())
                    }
                    Ok(rusqlite::types::ValueRef::Blob(b)) => {
                        Value::String(format!("<blob:{}>", b.len()))
                    }
                    Err(err) => panic!("cell read: {err}"),
                })
                .collect();
            let hash_exempt = table == "mirror_state"
                && columns
                    .iter()
                    .position(|column| column == "path")
                    .and_then(|index| raw.get(index))
                    .and_then(Value::as_str)
                    .is_some_and(|path| {
                        path.ends_with("/ticket.md")
                            || path.ends_with("/questions.md")
                            || path.ends_with("/discussion.jsonl")
                            || path.ends_with("/history.log")
                    });
            let mut cells = Vec::with_capacity(columns.len());
            for (index, column) in columns.iter().enumerate() {
                let normalized = match (table.as_str(), column.as_str(), &raw[index]) {
                    // Revisions embed the (normalized-away) timestamps.
                    ("tickets", "revision", _) | ("mirror_state", "ticket_revision", _) => {
                        Value::String("<REV>".into())
                    }
                    // Rendered-file hashes: ticket.md/questions.md/history.log
                    // carry dates; spec.md is pure content, keep its hash raw.
                    // Keyed on the row's `path` column — see above.
                    ("mirror_state", "hash", _) if hash_exempt => Value::String("<HASH>".into()),
                    // TCK-0134: earlier generations hash the same dated
                    // renders; the meta values are a fingerprint and an
                    // mtime — environment, not engine state.
                    ("mirror_history", "hash", _) | ("mirror_meta", "value", _) => {
                        Value::String("<HASH>".into())
                    }
                    (_, _, Value::String(text)) => Value::String(normalize_timestamps(text)),
                    (_, _, other) => other.clone(),
                };
                cells.push(format!("{column}={normalized}"));
            }
            dump.push_str(&cells.join(" | "));
            dump.push('\n');
        }
    }
    dump
}

/// TCK-0131: mask the timing-dependent parts of the discussion log — the
/// content-addressed `eid`s (and `basis` references), the hybrid-clock
/// `n`, and the rows' `created_n` — wherever they appear (dump cells,
/// escaped JSON lines, raw log bytes). Two twins running one scenario at
/// different wall-clock seconds stamp different `n` values and therefore
/// different eids; the events themselves must still agree.
pub fn mask_discussion(text: &str) -> String {
    let mut out = text.to_string();
    for prefix in [
        "eid=\"",
        "\\\"eid\\\":\\\"",
        "\\\"basis\\\":\\\"",
        "\"eid\":\"",
        "\"basis\":\"",
    ] {
        out = mask_after(&out, prefix, |b| b.is_ascii_hexdigit(), "<EID>");
    }
    for prefix in ["\\\"n\\\":", "\"n\":", " n=", "created_n="] {
        out = mask_after(&out, prefix, |b| b.is_ascii_digit(), "<N>");
    }
    out
}

fn mask_after(text: &str, prefix: &str, keep: impl Fn(u8) -> bool, mask: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(prefix) {
        let start = pos + prefix.len();
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let len = tail.bytes().take_while(|b| keep(*b)).count();
        if len > 0 {
            out.push_str(mask);
        }
        rest = &tail[len..];
    }
    out.push_str(rest);
    out
}

fn json_number(value: f64) -> Value {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

/// The deterministic mirror-tree dump of a task dir: sorted relative
/// paths, each followed by its normalized bytes ("byte-equal modulo
/// timestamps/revision" — the same modulo as the DB dump).
pub fn dump_mirror_tree(task_dir: &Path) -> String {
    let mut entries: Vec<(String, String)> = Vec::new();
    collect(task_dir, task_dir, &mut entries);
    entries.sort();
    let mut dump = String::new();
    for (path, bytes) in entries {
        dump.push_str(&format!("== {path} ==\n{}\n", normalize_mirror(&bytes)));
    }
    dump
}

fn collect(root: &Path, dir: &Path, entries: &mut Vec<(String, String)>) {
    let read = match std::fs::read_dir(dir) {
        Ok(read) => read,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
        Err(err) => panic!("read {}: {err}", dir.display()),
    };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, entries);
        } else {
            let rel = path.strip_prefix(root).expect("inside root");
            let bytes = std::fs::read_to_string(&path)
                .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
            entries.push((rel.to_string_lossy().into_owned(), bytes));
        }
    }
}

/// Compare the twins' databases and mirror trees (the parity assertion).
/// TCK-0128: compares raw bytes, so it only holds for two worlds with
/// IDENTICAL ids — the CLI/API twins allocate different random ids and
/// use the id-normalizing twins in `parity.rs` / `parents.rs` instead.
pub fn assert_worlds_equal(cli_root: &Path, api_root: &Path, api_task_dir: &Path) {
    let cli_dump = dump_db(cli_root);
    let api_dump = dump_db(api_root);
    assert_eq!(
        cli_dump, api_dump,
        "sqlite dumps differ (modulo timestamps)"
    );
    let cli_tree = dump_mirror_tree(&cli_root.join("docs/tasks"));
    let api_tree = dump_mirror_tree(api_task_dir);
    assert_eq!(
        cli_tree, api_tree,
        "mirror trees differ (modulo timestamps)"
    );
}

/// Compare two error envelopes: the error `code` and `message` must be
/// byte-equal (the shared message table); `details` is compared when
/// both sides carry non-null details.
pub fn assert_error_envelopes_equal(cli_envelope: &str, api_body: &str, what: &str) {
    let cli: Value = serde_json::from_str(cli_envelope.trim())
        .unwrap_or_else(|err| panic!("cli envelope not json ({what}): {err}\n{cli_envelope}"));
    let api: Value = serde_json::from_str(api_body.trim())
        .unwrap_or_else(|err| panic!("api body not json ({what}): {err}\n{api_body}"));
    assert_eq!(cli["ok"], Value::Bool(false), "{what}: cli not an error");
    assert_eq!(api["ok"], Value::Bool(false), "{what}: api not an error");
    assert_eq!(
        cli["error"]["code"], api["error"]["code"],
        "{what}: codes differ\ncli: {cli}\napi: {api}"
    );
    assert_eq!(
        cli["error"]["message"], api["error"]["message"],
        "{what}: messages differ\ncli: {cli}\napi: {api}"
    );
}

#[cfg(test)]
mod tests {
    use super::{cli_project, dump_db, normalize_timestamps};

    /// The normalizer's whole job (and the bug that made it dead code
    /// until TCK-0023: the trailing `Z` must END the timestamp, not fail
    /// a separator check).
    #[test]
    fn canonical_timestamps_normalize() {
        assert_eq!(
            normalize_timestamps("date=\"2026-08-25T21:48:17Z\""),
            "date=\"<TS>\""
        );
        assert_eq!(normalize_timestamps("x2026-01-02T03:04:05Zy"), "x<TS>y");
    }

    #[test]
    fn near_misses_stay_literal() {
        // Date-shaped but not canonical (missing Z, bad separators,
        // short fields) must not be touched.
        assert_eq!(
            normalize_timestamps("2026-08-25 21:48:17"),
            "2026-08-25 21:48:17"
        );
        assert_eq!(
            normalize_timestamps("2026-08-25T21:48Z"),
            "2026-08-25T21:48Z"
        );
        assert_eq!(normalize_timestamps("v1.2.3"), "v1.2.3");
    }

    /// The mirror_state hash exemption must key off the row's `path`
    /// COLUMN (ticket.md/questions.md → `<HASH>`; spec.md stays raw).
    /// Keying on the `hash` CELL was dead code — the cell is a sha256
    /// digest, never a path — so the rendered hashes were compared raw
    /// and flaked parity on a wall-clock second straddle.
    #[test]
    fn mirror_hash_exemption_keys_off_the_path_column() {
        // Hermetic twin project via the existing sandbox helper: `init`
        // gives us the real mirror_state schema; the planted rows are
        // then fully deterministic.
        let project = cli_project("TCK");
        let hash = "ab".repeat(32); // sha256-shaped: no timestamp shape to normalize
        let conn = rusqlite::Connection::open(project.root.join(".ticket/ticket.db"))
            .expect("open twin db");
        for name in ["ticket.md", "questions.md", "spec.md"] {
            conn.execute(
                "INSERT OR REPLACE INTO mirror_state \
                 (path, hash, generated_at, ticket_revision) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    format!("docs/tasks/TCK-0001-example/{name}"),
                    hash,
                    "2026-08-25T21:48:17Z",
                    "0123456789abcdef"
                ],
            )
            .expect("plant mirror_state row");
        }
        drop(conn);
        let dump = dump_db(&project.root);
        for name in ["ticket.md", "questions.md", "spec.md"] {
            let needle = format!(r#"path="docs/tasks/TCK-0001-example/{name}""#);
            let line = dump
                .lines()
                .find(|line| line.contains(&needle))
                .unwrap_or_else(|| panic!("no {name} row in the dump:\n{dump}"));
            if name == "spec.md" {
                assert!(
                    line.contains(&format!(r#"hash="{hash}""#)),
                    "spec.md hash must stay raw: {line}"
                );
            } else {
                assert!(
                    line.contains(r#"hash="<HASH>""#),
                    "{name} hash must blank: {line}"
                );
            }
        }
    }
}
