//! TCK-qhck: the CLI error contract, swept through the real binary.
//!
//! - **Usage errors** (clap): exit [`USAGE_EXIT`]; markdown mode prints
//!   clap's text on stderr with an empty stdout; `--json` anywhere in argv
//!   prints the `usage` envelope on stdout with an empty stderr
//!   ([`USAGE_JSON_ENVELOPE`]). Generated over every
//!   [`ticket::cli::live_command_paths`] entry, plus hand rows for the
//!   conflict / missing-value / missing-subcommand shapes.
//! - **Domain errors**: exit 1 (2 only for SPEC §6's documented
//!   needs-attention cases); markdown → `error: <message>` on stderr and an
//!   empty stdout; `--json` → exactly one `{"ok":false,"error":{code,
//!   message,details}}` line on stdout and an empty stderr. Every row also
//!   proves nothing was written (TCK-5cra: the raw DB dump, mirror tree,
//!   registry bytes, the world's file list) — on the very first failing
//!   command too ([`a_failing_first_command_writes_nothing`]).
//! - **Coverage guard**: every leaf command path has a domain row or is
//!   listed in [`NO_DOMAIN_ERROR`].

use crate::common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use common::{Out, World};

/// SPEC §6 (TCK-pcmt, q-1tyvc2j): clap usage errors exit 1 — 2 means only
/// needs-attention.
const USAGE_EXIT: i32 = 1;
/// SPEC §6 (TCK-pcmt, q-0kpz5af): under `--json` a usage error is the
/// `usage` envelope on stdout, stderr empty.
const USAGE_JSON_ENVELOPE: bool = true;

/// Leaf command paths (below `ticket`) with no domain error to provoke —
/// reviewed: `version` cannot fail; `serve` would bind a port (its only
/// cheap failure, project resolution, is shared with every row below);
/// `skill install|uninstall` and `project list` succeed with or without
/// a project.
const NO_DOMAIN_ERROR: &[&str] = &[
    "version",
    "serve",
    "skill install",
    "skill uninstall",
    "project list",
];

/// The shared world: an initialized project `KITE` with a ticket `t`
/// (one-line description, `t blocks o`, the assets `first.txt` = `asset`
/// and `second.txt`), a ticket `o` and a soft-deleted
/// ticket `d`. No theme op has run (the theme mirror is not exported yet),
/// and the last setup step creates a directory after its own pre-flight —
/// so every row's pre-flight finds bookkeeping to record (the task-dir
/// mtime) and must not (TCK-5cra).
struct Setup {
    world: World,
    project: PathBuf,
    t: String,
    o: String,
    d: String,
    asset: String,
}

impl Setup {
    fn new() -> Setup {
        let world = World::new();
        let project = world.dir("project");
        world.cli(&project).run(["init", "KITE"]).ok();
        let new = |title: &str| {
            let out = world.cli(&project).run(["task", "new", title]);
            out.ok();
            out.stdout.lines().next().expect("id line").to_string()
        };
        let (t, o, d) = (new("Target"), new("Other"), new("Gone"));
        world
            .cli(&project)
            .stdin("line one\n")
            .run(["task", &t, "desc", "set"])
            .ok();
        world
            .cli(&project)
            .run(["task", &t, "link", "add", "blocks", &o])
            .ok();
        world.cli(&project).run(["task", &d, "delete"]).ok();
        let attach = |name: &str| {
            let source = world.root().join(name);
            std::fs::write(&source, name).expect("asset source");
            let source = source.to_string_lossy();
            let args = ["--json", "task", &t, "asset", "add", &source];
            let out = world.cli(&project).run(args);
            let id = out.ok().json()["data"]["asset"]["id"].clone();
            id.as_str().expect("asset id").to_string()
        };
        let asset = attach("first.txt");
        attach("second.txt");
        // TCK-vhsa: an image one byte over the asset cap (sparse).
        std::fs::File::create(world.root().join("huge.png"))
            .and_then(|file| file.set_len(ticket::consts::ASSET_MAX_BYTES as u64 + 1))
            .expect("huge.png");
        new("Last");
        Setup {
            world,
            project,
            t,
            o,
            d,
            asset,
        }
    }

    /// Everything a failing command must leave untouched.
    fn snapshot(&self) -> String {
        snapshot_of(&self.world, &self.project)
    }
}

/// The world's file list, the registry bytes, the raw DB dump (nothing
/// masked: one world, before vs after) and the mirror tree.
fn snapshot_of(world: &World, project: &Path) -> String {
    let mut files = BTreeSet::new();
    list_files(world.root(), world.root(), &mut files);
    let registry = std::fs::read_to_string(world.registry_path()).unwrap_or_default();
    format!(
        "== files ==\n{}\n== registry ==\n{registry}\n== db ==\n{}\n== mirror ==\n{}",
        files.into_iter().collect::<Vec<_>>().join("\n"),
        common::api::dump_db_raw(project),
        common::api::dump_mirror_tree(&project.join("docs/tasks")),
    )
}

/// Relative paths of every file under `dir` (SQLite's transient WAL/SHM
/// side files excluded: readers create and drop them).
fn list_files(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).expect("read world dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            list_files(root, &path, out);
        } else {
            let rel = path.strip_prefix(root).expect("inside root");
            let rel = rel.to_string_lossy().into_owned();
            if !rel.ends_with("-wal") && !rel.ends_with("-shm") && !rel.ends_with("-journal") {
                out.insert(rel);
            }
        }
    }
}

/// `stdout` as exactly one JSON envelope line.
fn one_envelope(out: &Out, what: &str) -> Value {
    assert_eq!(
        out.stdout.lines().count(),
        1,
        "{what}: one envelope line expected:\n{}",
        out.stdout
    );
    assert!(out.stdout.ends_with('\n'), "{what}: {:?}", out.stdout);
    let envelope = out.json();
    let keys: Vec<&str> = envelope
        .as_object()
        .map(|map| map.keys().map(String::as_str).collect())
        .unwrap_or_default();
    assert_eq!(keys, ["error", "ok"], "{what}: {envelope}");
    assert_eq!(envelope["ok"], false, "{what}: {envelope}");
    let mut error_keys: Vec<&str> = envelope["error"]
        .as_object()
        .map(|map| map.keys().map(String::as_str).collect())
        .unwrap_or_default();
    error_keys.sort_unstable();
    assert_eq!(
        error_keys,
        ["code", "details", "message"],
        "{what}: {envelope}"
    );
    envelope
}

// --- usage errors --------------------------------------------------------------------

/// Markdown-mode usage error: exit, empty stdout, clap text on stderr.
fn assert_usage_plain(out: &Out, stderr_has: &str, what: &str) {
    assert_eq!(out.code, USAGE_EXIT, "{what}: exit\n{}", out.stderr);
    assert_eq!(out.stdout, "", "{what}: stdout");
    assert!(
        out.stderr.contains(stderr_has),
        "{what}: stderr lacks {stderr_has:?}:\n{}",
        out.stderr
    );
}

/// `--json` usage error: exit, then the `usage` envelope (or, were
/// [`USAGE_JSON_ENVELOPE`] false, the markdown shape). `details.text` is
/// clap's rendered error, uncoloured (its `Usage:` line names the args
/// clap saw, `--json` included, so it is not byte-equal to the markdown
/// run's stderr).
fn assert_usage_json(out: &Out, message: &str, clap_kind: &str, what: &str) {
    assert_eq!(
        out.code, USAGE_EXIT,
        "{what}: exit\n{}{}",
        out.stdout, out.stderr
    );
    if !USAGE_JSON_ENVELOPE {
        assert_eq!(out.stdout, "", "{what}: stdout");
        assert!(out.stderr.contains(message), "{what}: {}", out.stderr);
        return;
    }
    assert_eq!(out.stderr, "", "{what}: stderr");
    let envelope = one_envelope(out, what);
    let error = &envelope["error"];
    assert_eq!(error["code"], "usage", "{what}: {envelope}");
    assert_eq!(error["message"], message, "{what}: {envelope}");
    assert_eq!(
        error["details"]["clap_kind"], clap_kind,
        "{what}: {envelope}"
    );
    let text = error["details"]["text"].as_str().expect("details.text");
    assert!(!text.contains('\u{1b}'), "{what}: ANSI in JSON: {text:?}");
    if text.starts_with("error: ") {
        assert!(
            text.starts_with(&format!("error: {message}")),
            "{what}: details.text vs message: {text:?}"
        );
    }
}

/// Every command path, `<ID>` → a live ticket, with an unknown flag: the
/// same usage error in markdown and under a root `--json`.
#[test]
fn usage_sweep_unknown_flag_on_every_command_path() {
    let setup = Setup::new();
    let paths = ticket::cli::live_command_paths();
    assert!(paths.len() > 50, "suspiciously small tree: {paths:?}");
    for path in &paths {
        let mut args: Vec<String> = path
            .split(' ')
            .skip(1)
            .map(|token| match token {
                "<ID>" => setup.t.clone(),
                other => other.to_string(),
            })
            .collect();
        args.push("--no-such-flag".to_string());
        let plain = setup.world.cli(&setup.project).run(&args);
        assert_usage_plain(&plain, "", path);
        assert!(
            plain
                .stderr
                .starts_with("error: unexpected argument '--no-such-flag'"),
            "{path}: {}",
            plain.stderr
        );
        let json_args: Vec<String> = std::iter::once("--json".to_string())
            .chain(args.iter().cloned())
            .collect();
        let json = setup.world.cli(&setup.project).run(&json_args);
        assert_usage_json(
            &json,
            "unexpected argument '--no-such-flag' found",
            "unknown-argument",
            path,
        );
    }
}

/// One hand-written usage shape.
struct UsageRow {
    args: Vec<String>,
    /// Substring of the markdown stderr.
    stderr_has: &'static str,
    /// `error.message` / `details.clap_kind` with `--json` first in argv.
    message: &'static str,
    clap_kind: &'static str,
    /// The same with `--json` LAST in argv (after a stage-two `task <ID>`
    /// it rides the external capture); `None` = identical to the above.
    suffix: Option<(&'static str, &'static str)>,
}

#[test]
fn usage_hand_rows_conflicts_missing_values_and_subcommands() {
    let setup = Setup::new();
    let t = setup.t.as_str();
    let row = |args: &[&str], stderr_has, message, clap_kind| UsageRow {
        args: args.iter().map(|arg| arg.to_string()).collect(),
        stderr_has,
        message,
        clap_kind,
        suffix: None,
    };
    let rows = [
        row(
            &["bogus"],
            "error: unrecognized subcommand 'bogus'",
            "unrecognized subcommand 'bogus'",
            "invalid-subcommand",
        ),
        row(
            &["--project"],
            "error: a value is required for '--project <CODE>' but none was supplied",
            "a value is required for '--project <CODE>' but none was supplied",
            "invalid-value",
        ),
        row(
            &["list", "--open", "--closed"],
            "error: the argument '--open' cannot be used with '--closed'",
            "the argument '--open' cannot be used with '--closed'",
            "argument-conflict",
        ),
        row(
            &["task", t, "move", "todo", "--top", "--bottom"],
            "error: the argument '--top' cannot be used with '--bottom'",
            "the argument '--top' cannot be used with '--bottom'",
            "argument-conflict",
        ),
        row(
            &["task", t, "--nope"],
            "error: unexpected argument '--nope' found",
            "unexpected argument '--nope' found",
            "unknown-argument",
        ),
        // No subcommand and no ID: clap renders the `task` help (a usage
        // error, not help — exit 1). With `--json` after `task`, clap sees
        // an argument and reports the missing subcommand instead.
        UsageRow {
            suffix: Some((
                "'ticket task' requires a subcommand but one was not provided",
                "missing-subcommand",
            )),
            ..row(
                &["task"],
                "Usage: ticket task [OPTIONS] <COMMAND>",
                "a required subcommand or argument is missing",
                "display-help-on-missing-argument-or-subcommand",
            )
        },
    ];
    for row in &rows {
        let what = row.args.join(" ");
        let cli = || setup.world.cli(&setup.project);
        let plain = cli().run(&row.args);
        assert_usage_plain(&plain, row.stderr_has, &what);

        let prefix: Vec<&str> = std::iter::once("--json")
            .chain(row.args.iter().map(String::as_str))
            .collect();
        let json = cli().run(&prefix);
        assert_usage_json(&json, row.message, row.clap_kind, &what);

        let suffix: Vec<&str> = row
            .args
            .iter()
            .map(String::as_str)
            .chain(std::iter::once("--json"))
            .collect();
        let (message, clap_kind) = row.suffix.unwrap_or((row.message, row.clap_kind));
        let json = cli().run(&suffix);
        assert_usage_json(&json, message, clap_kind, &format!("{what} --json"));
    }
}

// --- domain errors -------------------------------------------------------------------

/// One curated domain failure, run in both modes.
struct Row {
    /// The command path below `ticket` (`live_command_paths` spelling).
    path: &'static str,
    args: Vec<String>,
    stdin: Option<Vec<u8>>,
    actor: Option<&'static str>,
    exit: i32,
    code: &'static str,
    /// Substrings of `error.message` (and so of the markdown line).
    msgs: Vec<String>,
}

impl Row {
    fn stdin(mut self, bytes: impl Into<Vec<u8>>) -> Row {
        self.stdin = Some(bytes.into());
        self
    }
    fn actor(mut self, name: &'static str) -> Row {
        self.actor = Some(name);
        self
    }
    fn exit(mut self, code: i32) -> Row {
        self.exit = code;
        self
    }
    fn also(mut self, msg: impl Into<String>) -> Row {
        self.msgs.push(msg.into());
        self
    }
}

/// A markdown `question add` refusal (TCK-vhsa).
fn md_row(t: &str, msg: &str, stdin: &str) -> Row {
    row(
        "task <ID> question add",
        &["task", t, "question", "add"],
        "invalid",
        msg,
    )
    .stdin(stdin.to_string())
}

fn row(path: &'static str, args: &[&str], code: &'static str, msg: impl Into<String>) -> Row {
    Row {
        path,
        args: args.iter().map(|arg| arg.to_string()).collect(),
        stdin: None,
        actor: None,
        exit: 1,
        code,
        msgs: vec![msg.into()],
    }
}

/// The curated table. `code`/`msg` are the behavior as found (TCK-qhck):
/// a change here is a contract change, not a refresh. `t`/`o`/`d` and
/// `root` are the [`Setup`]'s tickets and world root (`root/home` is
/// `$HOME`).
fn domain_rows(t: &str, o: &str, d: &str, asset: &str, root: &Path) -> Vec<Row> {
    let home = root.join("home");
    let home = home.to_string_lossy();
    let missing_file = root.join("no-such-file.png");
    let missing_file = missing_file.to_string_lossy();
    let source = root.join("second.txt");
    let source = source.to_string_lossy();
    let huge = root.join("huge.png");
    let huge = huge.to_string_lossy();
    let missing_dir = root.join("no-such-dir");
    let missing_dir = missing_dir.to_string_lossy();
    let not_found = |id: &str| format!("ticket {id} not found in project KITE");
    let no_actor = "no actor identity — claiming needs one";
    let unknown_project = "unknown project code \"NOPE\"; registered projects: KITE";
    let search_terms = (1..=33)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let mut rows = vec![
        // task / task new
        row(
            "task <ID>",
            &["task", "notanid"],
            "not-found",
            not_found("notanid"),
        ),
        row(
            "task new",
            &["task", "new", ""],
            "invalid",
            "title cannot be empty",
        ),
        row(
            "task new",
            &["task", "new", "x", "--status", "bogus"],
            "invalid",
            "invalid status \"bogus\": must be one of idea|backlog|todo|doing|done|canceled",
        ),
        // update
        row(
            "task <ID> update",
            &["task", t, "update"],
            "invalid",
            "patch is not valid JSON: ",
        )
        .stdin("{bad"),
        row(
            "task <ID> update",
            &["task", t, "update"],
            "invalid",
            "empty patch on stdin",
        )
        .stdin(""),
        row(
            "task <ID> update",
            &["task", t, "update"],
            "invalid",
            "unknown field(s): desc, spec",
        )
        .also("content fields belong to desc/spec commands")
        .stdin(r#"{"desc":"x","spec":"y"}"#),
        row(
            "task <ID> update",
            &["task", t, "update"],
            "invalid",
            "field \"title\" must be a string, got an integer",
        )
        .stdin(r#"{"title":5}"#),
        row(
            "task <ID> update",
            &["task", t, "update"],
            "invalid",
            "must be an integer or null",
        )
        .stdin(r#"{"release":"2"}"#),
        row(
            "task <ID> update",
            &["task", t, "update"],
            "invalid",
            "title cannot be null",
        )
        .stdin(r#"{"title":null}"#),
        // TCK-s19b: the reason note.
        row(
            "task <ID> update",
            &["task", t, "update", "--reason", "why"],
            "invalid",
            "a reason needs a status",
        )
        .stdin(r#"{"title":"Renamed"}"#),
        row(
            "task <ID> update",
            &["task", t, "update", "--reason", "why"],
            "invalid",
            "the reason was given twice",
        )
        .stdin(r#"{"status":"done","reason":"why"}"#),
        row(
            "task <ID> move",
            &["task", t, "move", "done", "--reason", " "],
            "invalid",
            "the reason is empty",
        ),
        row(
            "task <ID> claim",
            &["task", t, "claim", "--reason", "a\nb"],
            "invalid",
            "a reason is one line of plain text",
        )
        .actor("ada"),
        // edit without a terminal: SPEC §6 lists it under needs-attention.
        row(
            "task <ID> edit",
            &["task", t, "edit"],
            "invalid",
            "edit needs an interactive terminal",
        )
        .also(format!("`ticket task {t} desc set`"))
        .exit(2),
        row(
            "task <ID> move",
            &["task", t, "move", "bogus"],
            "invalid",
            "invalid status \"bogus\"",
        ),
        row(
            "task <ID> delete",
            &["task", t, "delete", "--purge"],
            "invalid",
            "--purge requires typed confirmation on a terminal",
        )
        .also(format!("`purge {t}`")),
        row(
            "task <ID> restore",
            &["task", t, "restore"],
            "invalid",
            format!("ticket {t} is not deleted — nothing to restore"),
        ),
        row(
            "task <ID> claim",
            &["task", t, "claim"],
            "invalid",
            no_actor,
        ),
        row(
            "task <ID> heartbeat",
            &["task", t, "heartbeat"],
            "invalid",
            no_actor,
        ),
        row(
            "task <ID> reclaim",
            &["task", t, "reclaim", "--ttl", "soon"],
            "invalid",
            "--ttl \"soon\" is not a duration",
        )
        .also("30m, 4h, 2d"),
        row(
            "task <ID> unclaim",
            &["task", t, "unclaim"],
            "invalid",
            no_actor,
        ),
        // desc / spec / report
        row(
            "task <ID> desc get",
            &["task", "KITE-zzzz", "desc", "get"],
            "not-found",
            not_found("KITE-zzzz"),
        ),
        row(
            "task <ID> spec get",
            &["task", "KITE-zzzz", "spec", "get"],
            "not-found",
            not_found("KITE-zzzz"),
        ),
        row(
            "task <ID> report get",
            &["task", "KITE-zzzz", "report", "get"],
            "not-found",
            not_found("KITE-zzzz"),
        ),
        row(
            "task <ID> report template",
            &["task", "KITE-zzzz", "report", "template"],
            "not-found",
            not_found("KITE-zzzz"),
        ),
    ];
    for target in ["desc", "spec", "report"] {
        let (set, append, patch) = match target {
            "desc" => (
                "task <ID> desc set",
                "task <ID> desc append",
                "task <ID> desc patch",
            ),
            "spec" => (
                "task <ID> spec set",
                "task <ID> spec append",
                "task <ID> spec patch",
            ),
            _ => (
                "task <ID> report set",
                "task <ID> report append",
                "task <ID> report patch",
            ),
        };
        rows.push(
            row(
                set,
                &["task", t, target, "set"],
                "invalid",
                format!("empty input on stdin for {target} set"),
            )
            .also("--allow-empty")
            .stdin(""),
        );
        rows.push(
            row(
                set,
                &["task", t, target, "set"],
                "invalid",
                format!("{target} set input is not valid UTF-8 (first invalid byte at offset 0)"),
            )
            .stdin(&b"\xff\xfe"[..]),
        );
        rows.push(
            row(
                append,
                &["task", t, target, "append"],
                "invalid",
                format!("empty input on stdin for {target} append"),
            )
            .stdin(""),
        );
        // TCK-0acv: what cannot be read, and what does not match.
        rows.push(
            row(
                patch,
                &["task", t, target, "patch"],
                "invalid",
                "not a patch: the first line is `new text`",
            )
            .also("<<<<<<< SEARCH")
            .stdin("new text\n"),
        );
        rows.push(
            row(
                patch,
                &["task", t, target, "patch"],
                "invalid",
                "block 1 of 1 matches no place in the",
            )
            .stdin("<<<<<<< SEARCH\nnowhere\n=======\nx\n>>>>>>> REPLACE\n"),
        );
    }
    let no_comment = format!("comment c-999 not found on ticket {t}");
    let no_question = format!("question q-999 not found on ticket {t}");
    rows.extend([
        // comments
        row(
            "task <ID> comment add",
            &["task", t, "comment", "add", "--target", "desc", "--from", "L99-C1", "--to", "L100-C1"],
            "invalid",
            "--from L99-C1: line 99 is out of range — the description has 1 line",
        )
        .stdin("hi"),
        row(
            "task <ID> comment add",
            &["task", t, "comment", "add", "--target", "title", "--from", "L1-C1", "--to", "L1-C2"],
            "invalid",
            "invalid target \"title\": must be one of desc|spec|report",
        )
        .stdin("hi"),
        row(
            "task <ID> comment list",
            &["task", t, "comment", "list", "--target", "title"],
            "invalid",
            "invalid target \"title\": must be one of desc|spec|report",
        ),
        row(
            "task <ID> comment list",
            &["task", t, "comment", "list", "--status", "bogus"],
            "invalid",
            "invalid status \"bogus\": must be one of open|closed|all",
        ),
        row("task <ID> comment close", &["task", t, "comment", "close", "c-999"], "not-found", no_comment.as_str()),
        row("task <ID> comment reopen", &["task", t, "comment", "reopen", "c-999"], "not-found", no_comment.as_str()),
        row("task <ID> comment edit", &["task", t, "comment", "edit", "c-999"], "not-found", no_comment.as_str())
            .stdin("new text"),
        row("task <ID> comment remove", &["task", t, "comment", "remove", "c-999"], "not-found", no_comment.as_str()),
        // questions
        row("task <ID> question add", &["task", t, "question", "add"], "invalid", "line 1: ")
            .stdin("nope"),
        // TCK-97av: the rich keys' validation — a valid line before the bad
        // one lands nothing either.
        row(
            "task <ID> question add",
            &["task", t, "question", "add"],
            "invalid",
            "line 2: at most one suggestion may be recommended (2 are)",
        )
        .stdin(concat!(
            "{\"question\":\"fine\"}\n",
            r#"{"question":"q","suggestions":[{"text":"a","recommended":true},{"text":"b","recommended":true}]}"#
        )),
        row(
            "task <ID> question add",
            &["task", t, "question", "add"],
            "invalid",
            "line 2: default 3 is out of range — the question has 2 suggestions",
        )
        .stdin(concat!(
            "{\"question\":\"fine\"}\n",
            r#"{"question":"q","suggestions":[{"text":"a"},{"text":"b"}],"default":3}"#
        )),
        row(
            "task <ID> question add",
            &["task", t, "question", "add"],
            "invalid",
            "line 1: default needs suggestions",
        )
        .stdin(r#"{"question":"q","default":1}"#),
        row(
            "task <ID> question add",
            &["task", t, "question", "add"],
            "invalid",
            "line 1: multiple needs at least 2 suggestions (1 given)",
        )
        .stdin(r#"{"question":"q","suggestions":[{"text":"a"}],"multiple":true}"#),
        // TCK-vhsa: the markdown front-end — every refusal names its
        // physical line and writes nothing (image files included).
        md_row(t, "line 2: text before the first \"# \" question", "\nstray\n# Q\n"),
        md_row(t, "line 2: question must be non-empty", "# Q\n#\n"),
        md_row(t, "line 3: option title must be non-empty", "# Q\n\n## \n"),
        md_row(t, "line 2: code fence opened here is never closed", "# Q\n```\n## a\n"),
        md_row(t, "line 1: front matter is never closed", "---\nblocking: true\n# Q\n"),
        md_row(t, "line 2: unknown front matter key \"pros\"", "---\npros: x\n---\n# Q\n"),
        md_row(
            t,
            "line 4: at most one suggestion may be recommended (2 are)",
            "# Q\nwhy\n## a (recommended)\n## b (recommended)\n",
        ),
        md_row(
            t,
            "line 2: default 3 is out of range — the question has 2 suggestions",
            "---\ndefault: 3\n---\n# Q\n## a\n## b\n",
        ),
        md_row(
            t,
            "line 2: multiple needs at least 2 suggestions (1 given)",
            "---\nmultiple: true\n---\n# Q\n## a\n",
        ),
        md_row(
            t,
            &format!("line 3: image {missing_file}: "),
            &format!("# Q\nwhy\n![a]({missing_file})\n## a\nA\n![fine](https://example.com/x.png)\n"),
        ),
        md_row(
            t,
            &format!("line 5: image {}: exceeds the 16.0 MiB asset cap", root.join("huge.png").display()),
            &format!("# Q\nwhy\n## a\n\n![a]({})\n", root.join("huge.png").display()),
        ),
        row(
            "task <ID> question list",
            &["task", t, "question", "list", "--status", "bogus"],
            "invalid",
            "invalid status \"bogus\": must be one of open|answered|resolved",
        ),
        row("task <ID> question answer", &["task", t, "question", "answer", "q-999", "--text", "hi"], "not-found", no_question.as_str()),
        row("task <ID> question approve", &["task", t, "question", "approve", "--suggestion", "1", "q-999"], "not-found", no_question.as_str()),
        row("task <ID> question resolve", &["task", t, "question", "resolve", "q-999"], "not-found", no_question.as_str()),
        row("task <ID> question reopen", &["task", t, "question", "reopen", "q-999"], "not-found", no_question.as_str()),
        // TCK-6cbv: the decision changes and the clarify flag.
        row("task <ID> question unapprove", &["task", t, "question", "unapprove", "q-999", "1"], "not-found", no_question.as_str()),
        row("task <ID> question unanswer", &["task", t, "question", "unanswer", "q-999"], "not-found", no_question.as_str()),
        row("task <ID> question clarify", &["task", t, "question", "clarify", "q-999", "--note", "why?"], "not-found", no_question.as_str()),
        row("task <ID> question unclarify", &["task", t, "question", "unclarify", "q-999"], "not-found", no_question.as_str()),
        // TCK-sydn: `question edit` — parse first (exactly one question,
        // the add's validation), then the question lookup.
        row("task <ID> question edit", &["task", t, "question", "edit", "q-999"], "not-found", no_question.as_str())
            .stdin("# Q\nwhy\n"),
        row(
            "task <ID> question edit",
            &["task", t, "question", "edit", "q-999"],
            "invalid",
            "question edit takes exactly one question (got 0)",
        )
        .stdin(""),
        row(
            "task <ID> question edit",
            &["task", t, "question", "edit", "q-999"],
            "invalid",
            "question edit takes exactly one question (got 2)",
        )
        .stdin("# A\n# B\n"),
        row(
            "task <ID> question edit",
            &["task", t, "question", "edit", "q-999"],
            "invalid",
            "line 1: default needs suggestions",
        )
        .stdin(r#"{"question":"q","default":1}"#),
        // TCK-1fxx: the read-only format printer resolves the ticket.
        row(
            "task <ID> question template",
            &["task", "KITE-zzzz", "question", "template"],
            "not-found",
            "ticket KITE-zzzz not found in project KITE",
        ),
        // links (folded from links_cli.rs `link_error_matrix`)
        row(
            "task <ID> link add",
            &["task", t, "link", "add", "related", t],
            "invalid",
            format!("cannot link ticket {t} to itself"),
        ),
        row(
            "task <ID> link add",
            &["task", t, "link", "add", "blocks", "KITE-zzzz"],
            "not-found",
            "ticket KITE-zzzz not found",
        ),
        row(
            "task <ID> link add",
            &["task", "KITE-zzzz", "link", "add", "blocks", t],
            "not-found",
            not_found("KITE-zzzz"),
        ),
        row(
            "task <ID> link add",
            &["task", t, "link", "add", "blocks", "PRJ-0002"],
            "invalid",
            "cannot link across projects: PRJ-0002 is not a KITE ticket",
        ),
        row(
            "task <ID> link add",
            &["task", t, "link", "add", "blocks", "junk"],
            "invalid",
            "cannot link across projects: junk is not a KITE ticket",
        ),
        row(
            "task <ID> link add",
            &["task", t, "link", "add", "blocks", o],
            "conflict",
            format!("link already exists: {t} blocks {o}"),
        ),
        row(
            "task <ID> link add",
            &["task", o, "link", "add", "blocks", d],
            "invalid",
            format!("cannot link to deleted ticket {d}"),
        )
        .also("`ticket list --all`")
        .also(format!("`ticket task {d} restore`")),
        row(
            "task <ID> link add",
            &["task", t, "link", "add", "blockedby", o],
            "invalid",
            "invalid link kind \"blockedby\"",
        )
        .also("blocks|blocked-by|related"),
        row(
            "task <ID> link remove",
            &["task", t, "link", "remove", "related", o],
            "not-found",
            format!("no such link: {t} related {o}"),
        ),
        row(
            "task <ID> link remove",
            &["task", t, "link", "remove", "blocked-by", o],
            "not-found",
            format!("no such link: {t} blocked-by {o}"),
        ),
        row("task <ID> links", &["task", "KITE-zzzz", "links"], "not-found", not_found("KITE-zzzz")),
        row("task <ID> brief", &["task", "KITE-zzzz", "brief"], "not-found", not_found("KITE-zzzz")),
        // assets
        row(
            "task <ID> asset add",
            &["task", t, "asset", "add", &missing_file],
            "io",
            format!("cannot open asset source {missing_file}"),
        ),
        row("task <ID> asset list", &["task", "KITE-zzzz", "asset", "list"], "not-found", not_found("KITE-zzzz")),
        row(
            "task <ID> asset get",
            &["task", t, "asset", "get", "a-009999"],
            "invalid",
            "asset get writes bytes to a file — pass -o <file>",
        ),
        row(
            "task <ID> asset get",
            &["task", t, "asset", "get", "a-009999", "-o", "out.bin"],
            "not-found",
            format!("asset a-009999 not found on ticket {t}"),
        ),
        row(
            "task <ID> asset replace",
            &["task", t, "asset", "replace", "a-009999", &source],
            "not-found",
            format!("asset a-009999 not found on ticket {t}"),
        ),
        row(
            "task <ID> asset replace",
            &["task", t, "asset", "replace", asset, &missing_file],
            "io",
            format!("cannot open asset source {missing_file}"),
        ),
        row(
            "task <ID> asset replace",
            &["task", t, "asset", "replace", asset, &huge],
            "invalid",
            "asset exceeds the 16.0 MiB cap",
        ),
        row(
            "task <ID> asset replace",
            &["task", t, "asset", "replace", asset, &source, "--if-sha", "zzzz"],
            "invalid",
            "--if-sha \"zzzz\" is not a sha256 prefix (4 to 64 hex digits)",
        ),
        row(
            "task <ID> asset replace",
            &["task", t, "asset", "replace", asset, &source, "--if-sha", "deadbeef"],
            "conflict",
            format!("asset {asset} changed: its sha256 is now"),
        )
        .also(format!("`ticket task {t} asset get {asset} -o <file>`")),
        row(
            "task <ID> asset update",
            &["task", t, "asset", "update", asset],
            "invalid",
            "asset update changes nothing without a flag",
        ),
        row(
            "task <ID> asset update",
            &["task", t, "asset", "update", "a-009999", "--caption", "x"],
            "not-found",
            format!("asset a-009999 not found on ticket {t}"),
        ),
        row(
            "task <ID> asset update",
            &["task", t, "asset", "update", asset, "--caption", "x", "--name", ".."],
            "invalid",
            "--name \"..\" sanitizes to nothing",
        ),
        row(
            "task <ID> asset update",
            &["task", t, "asset", "update", asset, "--caption", "x", "--name", "second.txt"],
            "conflict",
            "\"second.txt\" is the name of asset",
        ),
        row(
            "task <ID> asset versions",
            &["task", t, "asset", "versions", "a-009999"],
            "not-found",
            format!("asset a-009999 not found on ticket {t}"),
        ),
        row(
            "task <ID> asset remove",
            &["task", t, "asset", "remove", "a-009999"],
            "not-found",
            format!("asset a-009999 not found on ticket {t}"),
        ),
        // board / streams / search
        row(
            "list",
            &["list", "--status", "bogus"],
            "invalid",
            "invalid status \"bogus\": must be one of idea|backlog|todo|doing|done|canceled, or one of the group words open|closed",
        ),
        row(
            "order get",
            &["order", "bogus", "get"],
            "invalid",
            "invalid status \"bogus\": must be one of the open statuses idea|backlog|todo|doing",
        ),
        row(
            "order set",
            &["order", "todo", "set"],
            "not-found",
            "ticket KITE-zzzz not found in project KITE — check the id, or run `ticket order todo`",
        )
        .stdin("KITE-zzzz\n"),
        row(
            "changes",
            &["changes", "--since", "2026-99-01"],
            "invalid",
            "--since \"2026-99-01\" is not a date — give `last`, a UTC date (2026-11-24 or 2026-11-24T09:30:00Z) or a git commit (HEAD~3, a branch, a tag, a hash)",
        ),
        row("doc comment list", &["doc", "comment", "list", "nope.md"], "not-found", "not a file git sees in this project"),
        row("doc comment list", &["doc", "comment", "list", "--status", "done"], "invalid", "must be one of open|closed|all"),
        row("doc comment close", &["doc", "comment", "close", "c-999"], "not-found", "no comment c-999 on a document"),
        row("doc comment reopen", &["doc", "comment", "reopen", "c-999"], "not-found", "no comment c-999 on a document"),
        row("next", &["next", "--stream", "nope"], "not-found", "no stream \"nope\""),
        row("next", &["next", "--claim"], "invalid", no_actor),
        row("next", &["next", "--stream", "nope", "--claim"], "not-found", "no stream \"nope\"")
            .actor("agent-a"),
        row(
            "ready",
            &["ready", "--status", "done"],
            "invalid",
            "\"done\" is a closed status",
        ),
        row("stream set", &["stream", "set"], "invalid", "streams not saved — the input names no stream")
            .stdin("garbage\n"),
        row("stream ready", &["stream", "ready", "--project", "NOPE"], "not-found", unknown_project),
        row("stream claim", &["stream", "claim", "nope"], "not-found", "no stream \"nope\"")
            .actor("agent-a"),
        row("stream release", &["stream", "release", "nope"], "not-found", "no stream \"nope\"")
            .actor("agent-a"),
        row("stream clear", &["stream", "clear", "--project", "NOPE"], "not-found", unknown_project),
        row(
            "search",
            &["search", &search_terms],
            "invalid",
            "search query too complex: 33 terms (cap 32)",
        ),
        row(
            "query",
            &["query", "is:open has:spaces"],
            "invalid",
            "position 12: \"spaces\" is not a value of has:",
        ),
        // themes (folded from theme_cli.rs `theme_add_error_matrix`)
        row("theme list", &["theme", "list", "--project", "NOPE"], "not-found", unknown_project),
        row(
            "theme add",
            &["theme", "add", "!!! ,,, ???"],
            "invalid",
            "cannot derive a slug from name \"!!! ,,, ???\"",
        )
        .also("pass an explicit --slug"),
        // '=' form: a bare "-nope" value would parse as a flag.
        row(
            "theme add",
            &["theme", "add", "Bad one", "--slug=-nope"],
            "invalid",
            "invalid slug \"-nope\": must match ^[a-z0-9][a-z0-9-]*$",
        ),
        row("theme add", &["theme", "add", "Bad two", "--slug", "Nope"], "invalid", "invalid slug \"Nope\""),
        row(
            "theme add",
            &["theme", "add", "Bad three", "--slug", "a23456789012345678901234567890123"],
            "invalid",
            "at most 32 characters",
        ),
        row("theme add", &["theme", "add", "Bad four", "--slug", "no spaces"], "invalid", "invalid slug \"no spaces\""),
        row(
            "theme add",
            &["theme", "add", "Bad color", "--color", "#12345"],
            "invalid",
            "invalid color \"#12345\": must be #rrggbb",
        ),
        row(
            "theme add",
            &["theme", "add", "A Very Long Theme Name That Derives Way Past Thirty Two Characters"],
            "invalid",
            "pass an explicit --slug",
        ),
        row(
            "theme rename",
            &["theme", "rename", "nope", "--name", "New"],
            "not-found",
            "theme \"nope\" not found",
        ),
        row("theme delete", &["theme", "delete", "nope"], "not-found", "theme \"nope\" not found"),
        // templates (TCK-e97g)
        row("template list", &["template", "list", "--project", "NOPE"], "not-found", unknown_project),
        row(
            "template show",
            &["template", "show", "../bug"],
            "not-found",
            "no template \"../bug\" — there are: bug, feature, spike",
        ),
        row("template install", &["template", "install", "--project", "NOPE"], "not-found", unknown_project),
        row(
            "task new",
            &["task", "new", "X", "--template", "nope"],
            "not-found",
            "no template \"nope\" — there are: bug, feature, spike",
        ),
        // projects / sync / init
        row("project show", &["project", "show", "--project", "NOPE"], "not-found", unknown_project),
        row(
            "project questions",
            &["project", "questions", "--status", "bogus"],
            "invalid",
            "invalid status \"bogus\": must be one of open|answered|resolved (open is the default)",
        ),
        row(
            "project unregister",
            &["project", "unregister", "NOPE"],
            "not-found",
            "project \"NOPE\" is not registered; registered projects: KITE",
        ),
        row(
            "project register",
            &["project", "register", &missing_dir],
            "not-found",
            format!("no such directory: {missing_dir}"),
        ),
        row(
            "sync",
            &["sync", "--keep-file", "nope.md"],
            "not-found",
            "no current conflict matches 'nope.md'",
        ),
        row(
            "init",
            &["init", "ABC", "--path", &home],
            "invalid",
            format!("refusing to use the home directory {home} as a Ticket project"),
        ),
    ]);
    rows.extend(feature_gated_rows());
    rows
}

/// `similar` / `index` in the default build: the live `not-implemented`
/// kind (`error.rs`), a pointer to the feature.
#[cfg(not(feature = "embeddings"))]
fn feature_gated_rows() -> Vec<Row> {
    let pointer =
        "built without the embeddings feature — rebuild the binary with `--features embeddings`";
    vec![
        row("similar", &["similar", "x"], "not-implemented", pointer),
        row(
            "index status",
            &["index", "status"],
            "not-implemented",
            pointer,
        ),
        row(
            "index build",
            &["index", "build"],
            "not-implemented",
            pointer,
        ),
    ]
}

/// The live commands under `--features embeddings`.
#[cfg(feature = "embeddings")]
fn feature_gated_rows() -> Vec<Row> {
    let unknown_project = "unknown project code \"NOPE\"; registered projects: KITE";
    vec![
        row(
            "similar",
            &["similar", "KITE-zzzz"],
            "not-found",
            "ticket KITE-zzzz not found",
        ),
        row(
            "index status",
            &["index", "status", "--project", "NOPE"],
            "not-found",
            unknown_project,
        ),
        row(
            "index build",
            &["index", "build", "--project", "NOPE"],
            "not-found",
            unknown_project,
        ),
    ]
}

/// Run `row` in markdown and `--json` mode and assert the contract.
fn check_row(setup: &Setup, row: &Row) {
    let what = row.args.join(" ");
    let run = |json: bool| {
        let mut cli = setup.world.cli(&setup.project);
        if let Some(actor) = row.actor {
            cli = cli.actor(actor);
        }
        if let Some(bytes) = &row.stdin {
            cli = cli.stdin(bytes.clone());
        }
        let args: Vec<&str> = json
            .then_some("--json")
            .into_iter()
            .chain(row.args.iter().map(String::as_str))
            .collect();
        cli.run(args)
    };
    let before = setup.snapshot();

    let md = run(false);
    assert_eq!(md.code, row.exit, "{what}: markdown exit\n{}", md.stderr);
    assert_eq!(md.stdout, "", "{what}: markdown stdout");

    let json = run(true);
    assert_eq!(json.code, row.exit, "{what}: --json exit\n{}", json.stdout);
    assert_eq!(json.stderr, "", "{what}: --json stderr");
    let envelope = one_envelope(&json, &what);
    let error = &envelope["error"];
    assert_eq!(error["code"], row.code, "{what}: {envelope}");
    let message = error["message"].as_str().expect("error.message");
    for msg in &row.msgs {
        assert!(
            message.contains(msg.as_str()),
            "{what}: message lacks {msg:?}: {message}"
        );
    }
    // The markdown line is the same message.
    assert_eq!(
        md.stderr,
        format!("error: {message}\n"),
        "{what}: markdown stderr"
    );

    assert_eq!(setup.snapshot(), before, "{what}: a failing command wrote");
}

#[test]
fn domain_errors_hold_the_contract_in_both_modes() {
    let setup = Setup::new();
    assert_eq!(setup.world.home(), setup.world.root().join("home"));
    let rows = domain_rows(
        &setup.t,
        &setup.o,
        &setup.d,
        &setup.asset,
        setup.world.root(),
    );
    for row in &rows {
        check_row(&setup, row);
    }
}

/// TCK-5cra: the FIRST command of a fresh git-tracked project fails and
/// writes nothing — no bootstrap marker, no git fingerprint or task-dir
/// mtime, no seed-theme export (`_themes/*.toml`, `mirror_themes`,
/// `mirror_state`). Each case gets its own world: the lazy pre-flights
/// run once per database.
#[test]
fn a_failing_first_command_writes_nothing() {
    if !common::require_git() {
        return;
    }
    let cases: &[&[&str]] = &[
        &["theme", "add", "!!!"],
        &["theme", "add", "Core", "--slug", "core"],
        &["theme", "rename", "nope"],
        &["theme", "rename", "nope", "--name", "New"],
        &["theme", "delete", "nope"],
        &["task", "KITE-zzzz", "move", "done"],
        &["task", "new", "X", "--parent", "KITE-zzzz"],
        &["task", "new", "X", "--template", "nope"],
        &["doc", "comment", "close", "c-999"],
        &["sync", "--keep-file", "nope.md"],
        &["sync", "--reindex", "--keep-db", "nope.md"],
    ];
    for args in cases {
        let what = args.join(" ");
        let world = World::new();
        let project = world.dir("project");
        common::git(&project, &["init", "-q"]);
        world.cli(&project).run(["init", "KITE"]).ok();
        common::commit_all(&project, "init");
        let before = snapshot_of(&world, &project);
        let out = world.cli(&project).run(args.iter().copied());
        assert_eq!(out.code, 1, "{what}: exit\n{}{}", out.stdout, out.stderr);
        assert_eq!(
            snapshot_of(&world, &project),
            before,
            "{what}: a failing first command wrote"
        );
    }
}

// --- coverage guard ------------------------------------------------------------------

/// Every leaf command path has a domain row or a reviewed
/// [`NO_DOMAIN_ERROR`] entry — a new command needs one of the two.
#[test]
fn every_leaf_command_has_a_domain_row() {
    // Placeholder names: the guard reads paths and argv only, no spawns.
    let rows = domain_rows(
        "KITE-aaaa",
        "KITE-bbbb",
        "KITE-cccc",
        "a-7k2m9xq",
        Path::new("/world"),
    );
    let paths: Vec<String> = ticket::cli::live_command_paths()
        .into_iter()
        .filter_map(|path| path.strip_prefix("ticket ").map(str::to_string))
        .collect();
    let leaves: Vec<&String> = paths
        .iter()
        .filter(|path| {
            let prefix = format!("{path} ");
            !paths.iter().any(|other| other.starts_with(&prefix))
        })
        .collect();

    // Each row's path is real, and its argv spells that path in order.
    for row in &rows {
        assert!(
            paths.iter().any(|path| path == row.path),
            "row path {:?} is not a live command path",
            row.path
        );
        let mut args = row.args.iter();
        for token in row.path.split(' ').filter(|token| *token != "<ID>") {
            assert!(
                args.any(|arg| arg == token),
                "row {:?} argv {:?} does not spell its path",
                row.path,
                row.args
            );
        }
    }
    for listed in NO_DOMAIN_ERROR {
        assert!(
            leaves.iter().any(|leaf| leaf == listed),
            "NO_DOMAIN_ERROR entry {listed:?} is not a leaf command"
        );
        assert!(
            !rows.iter().any(|row| row.path == *listed),
            "NO_DOMAIN_ERROR entry {listed:?} has a row — drop it from the list"
        );
    }
    let uncovered: Vec<&&String> = leaves
        .iter()
        .filter(|leaf| {
            !NO_DOMAIN_ERROR.contains(&leaf.as_str()) && !rows.iter().any(|row| row.path == ***leaf)
        })
        .collect();
    assert!(
        uncovered.is_empty(),
        "leaf commands with no domain row (add one, or a reviewed NO_DOMAIN_ERROR entry): {uncovered:?}"
    );
}
