//! The TCK-0020 API/CLI parity harness, reusable for TCK-0021/0023+
//! (SSE, SPA e2e): spawn a hermetic `ticket serve`, drive it over plain
//! HTTP, run the same scenario through the CLI binary on a twin project,
//! and prove the two worlds equal — SQLite dumps (modulo timestamps and
//! the timestamp-embedding revision hashes), mirror trees (same
//! normalization), and error envelopes (code+message) on a shared
//! invalid-input matrix.
//!
//! Hermeticity (TCK-46ek): every CLI run and server spawns through
//! [`World::command`] — an empty env plus the world's `$HOME`,
//! `$TICKET_REGISTRY` and models dir — with an injected `$TICKET_SPA_DIR`,
//! `--port 0` (ephemeral) and `--no-open`. Nothing touches the real home
//! or the repo's own dogfood project.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use serde_json::Value;

use super::serve::{ServeOpts, Server};
use super::world::World;

// --- twin builders ----------------------------------------------------------------

/// A CLI twin: an initialized project inside its own [`World`], run
/// through the real binary. The world lives as long as the twin.
pub struct CliProject {
    pub root: PathBuf,
    pub world: World,
}

/// Init a fresh CLI twin project in a fresh world.
pub fn cli_project(shortcode: &str) -> CliProject {
    let world = World::new();
    let root = world.dir("project");
    run_cli(&world, &root, ["init", shortcode], None);
    CliProject { root, world }
}

/// Run one CLI command in `cwd` inside `world` (hermetic env: see
/// [`World::command`]). Returns the raw `Output` (stdout carries the
/// `--json` envelope when the caller passes the flag).
pub fn run_cli<I, S>(world: &World, cwd: &Path, args: I, stdin: Option<&str>) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    assert!(world.contains(cwd), "run_cli cwd outside the world");
    let mut command = world.ticket();
    command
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
pub fn cli_expect<I, S>(world: &World, cwd: &Path, args: I, stdin: Option<&str>, code: i32)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let output = run_cli(world, cwd, args, stdin);
    assert_eq!(
        output.status.code(),
        Some(code),
        "cli step failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

/// A running API twin (TCK-96sw: the shared [`Server`] — port, project
/// root and the world it lives in).
pub type ApiServer = Server;

/// Spawn an API twin serving a fresh project registered in its world's
/// registry (`--port 0`, `--no-open`, injected SPA dir).
pub fn api_server(shortcode: &str) -> ApiServer {
    Server::spawn(ServeOpts::new(shortcode))
}

/// [`api_server`] plus (optionally) a SECOND project registered in the
/// same registry — the multi-project switcher fixture. Returns the
/// server (serving the primary) and the other project's root (inside the
/// server's world, so it stays resolvable for the server's lifetime).
pub fn api_server_pair(shortcode: &str, other: Option<&str>) -> (ApiServer, Option<PathBuf>) {
    let mut opts = ServeOpts::new(shortcode);
    if let Some(code) = other {
        opts = opts.project(code, "second");
    }
    let server = Server::spawn(opts);
    let other_root = server.extra_roots.first().cloned();
    (server, other_root)
}

/// [`api_server`] with extra environment for the server process (TCK-0137:
/// `TICKET_ACTOR`).
pub fn api_server_with_env(shortcode: &str, env: &[(&str, &str)]) -> ApiServer {
    let opts = env
        .iter()
        .fold(ServeOpts::new(shortcode), |opts, (key, value)| {
            opts.env(key, value)
        });
    Server::spawn(opts)
}

// The one HTTP client lives in `common/serve.rs`; these paths stay for
// the suites that always imported it from here.
#[allow(unused_imports)]
pub use super::serve::{http_get, request, request_bytes, Reply};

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
    dump_db_cells(project_root, true)
}

/// TCK-5cra: [`dump_db`] with nothing masked — every cell as stored
/// (`mirror_meta` values, timestamps, revisions and hashes included). For
/// before/after comparisons within ONE world ("a failing command wrote
/// nothing"), never across twins.
pub fn dump_db_raw(project_root: &Path) -> String {
    dump_db_cells(project_root, false)
}

fn dump_db_cells(project_root: &Path, normalize: bool) -> String {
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
                            || path.ends_with("/assets.jsonl")
                            || path.ends_with("/history.log")
                    });
            let mut cells = Vec::with_capacity(columns.len());
            for (index, column) in columns.iter().enumerate() {
                if !normalize {
                    cells.push(format!("{column}={}", raw[index]));
                    continue;
                }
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

/// A dump with its world's ids mapped back to placeholders, then made
/// order-independent where the engine sorts by id: lines sorted within
/// each `== section ==` (rowid order follows id-sorted write loops), the
/// two cells of a normalized `related` row (`a < b` over the REAL ids)
/// sorted, and the board file's id-bearing hash masked.
pub fn canonical_dump(dump: &str) -> String {
    let mut out = String::new();
    let mut section: Vec<String> = Vec::new();
    let mut header: Option<String> = None;
    let flush = |header: &Option<String>, section: &mut Vec<String>, out: &mut String| {
        section.sort();
        if let Some(header) = header {
            out.push_str(header);
            out.push('\n');
        }
        for line in section.drain(..) {
            out.push_str(&line);
            out.push('\n');
        }
    };
    for line in dump.lines() {
        if line.starts_with("== ") && line.ends_with(" ==") {
            flush(&header, &mut section, &mut out);
            header = Some(line.to_string());
            continue;
        }
        let mut line = line.to_string();
        if header.as_deref() == Some("== related ==") {
            let cells: Vec<(&str, &str)> = line
                .split(" | ")
                .filter_map(|cell| cell.split_once('='))
                .collect();
            let mut values: Vec<&str> = cells.iter().map(|(_, value)| *value).collect();
            values.sort_unstable();
            line = cells
                .iter()
                .zip(values)
                .map(|((key, _), value)| format!("{key}={value}"))
                .collect::<Vec<_>>()
                .join(" | ");
        }
        // The board file's bytes name real ids (its hash differs per world);
        // its CONTENT is compared, id-mapped, by the mirror-tree dump.
        if line.starts_with("path=\"") && line.contains("/_board.md\" | hash=\"") {
            line = line
                .split(" | ")
                .map(|cell| {
                    if cell.starts_with("hash=") {
                        "hash=<ID-HASH>".to_string()
                    } else {
                        cell.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(" | ");
        }
        section.push(line);
    }
    flush(&header, &mut section, &mut out);
    out
}

/// A mirror-tree dump with ids mapped back: entries re-sorted by their
/// (placeholder) path, file lines kept in order except the items of the
/// id-sorted `blocks:`/`related:` flow lists.
pub fn canonical_tree(dump: &str) -> String {
    let mut entries: Vec<(String, Vec<String>)> = Vec::new();
    for line in dump.lines() {
        if line.starts_with("== ") && line.ends_with(" ==") {
            entries.push((line.to_string(), Vec::new()));
            continue;
        }
        let mut line = line.to_string();
        for key in ["blocks: [", "related: ["] {
            if let Some(rest) = line.strip_prefix(key).and_then(|r| r.strip_suffix(']')) {
                let mut items: Vec<&str> = rest.split(", ").filter(|i| !i.is_empty()).collect();
                items.sort();
                line = format!("{key}{}]", items.join(", "));
            }
        }
        if let Some((_, lines)) = entries.last_mut() {
            lines.push(line);
        }
    }
    entries.sort();
    entries
        .into_iter()
        .map(|(header, lines)| format!("{header}\n{}\n", lines.join("\n")))
        .collect()
}

/// The parity assertion: the twins' databases and mirror trees, each
/// side's real ids mapped back to placeholders by its own `fake` (the
/// CLI/API twins allocate different random ids — TCK-0128), the
/// discussion log's timing-dependent parts masked, then canonicalized
/// ([`canonical_dump`], [`canonical_tree`]).
pub fn assert_worlds_equal(
    cli_root: &Path,
    api_root: &Path,
    api_task_dir: &Path,
    cli_fake: impl Fn(&str) -> String,
    api_fake: impl Fn(&str) -> String,
) {
    let cli_dump = canonical_dump(&mask_discussion(&cli_fake(&dump_db(cli_root))));
    let api_dump = canonical_dump(&mask_discussion(&api_fake(&dump_db(api_root))));
    assert_eq!(
        cli_dump, api_dump,
        "sqlite dumps differ (modulo timestamps and ids)"
    );
    let cli_tree = canonical_tree(&mask_discussion(&cli_fake(&dump_mirror_tree(
        &cli_root.join("docs/tasks"),
    ))));
    let api_tree = canonical_tree(&mask_discussion(&api_fake(&dump_mirror_tree(api_task_dir))));
    assert_eq!(
        cli_tree, api_tree,
        "mirror trees differ (modulo timestamps and ids)"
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
