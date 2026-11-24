//! TCK-0006 end-to-end tests through the real binary (real exit codes):
//! stdin bytes reaching the store and `get` writing them raw, bare `desc` =
//! get, the empty-input / non-UTF-8 guards' exit codes and streams,
//! `--allow-empty` parsing, soft-delete semantics, JSON envelopes, the exact summary line, and the
//! truthfulness of `edit`'s non-TTY hint now that `desc set` exists.
//! Hermeticity (TCK-46ek): every spawn runs in a `common::World` (empty
//! env plus the world HOME, registry and models dir), projects are
//! tempdirs inside it.

use crate::common;

use assert_cmd::Command;
use predicates::str::{contains, is_empty};
use rusqlite::Connection;
use tempfile::TempDir;

use common::World;

use ticket::hashes::{doc_hash, revision};
use ticket::model::Ticket;

fn ticket(world: &World) -> Command {
    world.cli(world.root()).cmd()
}

fn cli_sandbox(shortcode: &str) -> (World, TempDir) {
    let world = World::new();
    let project = tempfile::tempdir_in(world.root()).unwrap();
    ticket(&world)
        .current_dir(project.path())
        .args(["init", shortcode])
        .assert()
        .code(0);
    (world, project)
}

fn create_one(world: &World, project: &TempDir, title: &str) -> String {
    let out = ticket(world)
        .current_dir(project.path())
        .args(["task", "new", title])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out)
        .expect("utf8 stdout")
        .lines()
        .next()
        .unwrap_or_else(|| panic!("task new printed no ID line"))
        .to_string()
}

fn db(project: &TempDir) -> Connection {
    Connection::open(project.path().join(".ticket").join("ticket.db")).unwrap()
}

fn ticket_row(project: &TempDir, id: &str) -> Ticket {
    db(project)
        .query_row(
            "SELECT id, num, title, status, theme, release, created_at, modified_at, closed_at, \
             desc_hash, spec_hash, revision, description, spec, deleted_at, card_rank, \
             status_changed_at, status_history, report, report_hash FROM tickets WHERE id = ?1",
            [id],
            |r| {
                Ok(Ticket {
                    id: r.get(0)?,
                    was: None,
                    num: r.get(1)?,
                    title: r.get(2)?,
                    status: r.get(3)?,
                    theme: r.get(4)?,
                    release: r.get(5)?,
                    card_rank: r.get(15)?,
                    created_at: r.get(6)?,
                    modified_at: r.get(7)?,
                    closed_at: r.get(8)?,
                    status_changed_at: r.get(16)?,
                    status_history: ticket::model::decode_status_history(
                        r.get::<_, Option<String>>(17)?.as_deref(),
                    ),
                    desc_hash: r.get(9)?,
                    spec_hash: r.get(10)?,
                    report_hash: r.get("report_hash")?,
                    revision: r.get(11)?,
                    description: r.get(12)?,
                    spec: r.get(13)?,
                    report: r.get("report")?,
                    deleted_at: r.get(14)?,
                    assignee: None,
                    claimed_at: None,
                    lease: None,
                })
            },
        )
        .unwrap()
}

/// stdout of a successful command, as a String.
fn stdout_of(cmd: &mut Command) -> String {
    let out = cmd.assert().code(0).get_output().stdout.clone();
    String::from_utf8(out).expect("utf8 stdout")
}

// --- stdin / stdout wiring -----------------------------------------------------------

/// Wiring only (the tricky-markdown matrix, hashes and the canonical no-op
/// are pinned in `content_commands.rs` / `content_store.rs`): CRLF bytes and
/// an 80 KB line survive the stdin pipe, a write prints exactly one stdout
/// line, and `get` writes the stored bytes raw (no extra newline).
#[test]
fn stdin_bytes_reach_the_store_and_get_writes_them_raw() {
    let (world, project) = cli_sandbox("RT");
    let id = create_one(&world, &project, "Round trip");

    let raw = "Intro with `ticks`:\r\n\r\n```rust\r\nfn main() {\r\n    \
               println!(\"\\`\");\r\n}\r\n```\r\n";
    let expected = "Intro with `ticks`:\n\n```rust\nfn main() {\n    \
                    println!(\"\\`\");\n}\n```\n";
    let out = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["task", &id, "spec", "set"])
            .write_stdin(raw),
    );
    assert_eq!(out.lines().count(), 1, "summary only: {out:?}");
    let got = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["task", &id, "spec", "get"]),
    );
    assert_eq!(
        got, expected,
        "stored bytes verbatim after canonicalization"
    );

    let unicode_and_long = format!("Ünïcödé — 汉字 🎫\n{}\n", "y".repeat(80_000));
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin(unicode_and_long.clone())
        .assert()
        .code(0);
    let got = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["task", &id, "desc"]),
    );
    assert_eq!(got, unicode_and_long);
}

#[test]
fn bare_desc_equals_desc_get() {
    let (world, project) = cli_sandbox("BG");
    let id = create_one(&world, &project, "Bare get");
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin("body line\n")
        .assert()
        .code(0);
    let bare = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["task", &id, "desc"]),
    );
    let get = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["task", &id, "desc", "get"]),
    );
    assert_eq!(bare, "body line\n");
    assert_eq!(bare, get, "bare desc is desc get");
}

// --- summary line exactness --------------------------------------------------------

#[test]
fn the_summary_line_is_spec_exact_with_truncated_prefixes() {
    let (world, project) = cli_sandbox("SM");
    let id = create_one(&world, &project, "Summary");
    let before = ticket_row(&project, &id);

    let out = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["task", &id, "spec", "set"])
            .write_stdin("# One\n\n# Two\n# Three\n"),
    );
    let after = ticket_row(&project, &id);
    let expected = format!(
        "spec: {} → {} lines · hash {}→{} · rev {}→{}\n",
        ticket::render::canonical_line_count(&before.spec),
        ticket::render::canonical_line_count(&after.spec),
        &before.spec_hash[..4],
        &after.spec_hash[..4],
        &before.revision[..8],
        &after.revision[..8],
    );
    assert_eq!(out, expected, "byte-exact spec-format summary line");

    // desc names itself.
    let out = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["task", &id, "desc", "set"])
            .write_stdin("single line\n"),
    );
    assert!(out.starts_with("desc: 0 → 1 lines · hash "), "{out:?}");
}

// --- guards --------------------------------------------------------------------------

/// Wiring only (the hint text, the clearing write and the append no-op are
/// pinned in `content_commands.rs`): empty stdin exits 1 on stderr for every
/// write verb, and `--allow-empty` turns the same pipe into exit 0.
#[test]
fn empty_stdin_exits_1_and_allow_empty_exits_0() {
    let (world, project) = cli_sandbox("EM");
    let id = create_one(&world, &project, "Empty guard");

    for args in [
        vec!["desc", "set"],
        vec!["spec", "set"],
        vec!["desc", "append"],
        vec!["spec", "append"],
    ] {
        let full: Vec<&str> = std::iter::once(&id[..])
            .chain(args.iter().copied())
            .collect();
        ticket(&world)
            .current_dir(project.path())
            .args(["task"])
            .args(&full)
            .write_stdin("")
            .assert()
            .code(1)
            .stdout(is_empty())
            .stderr(contains("--allow-empty"));
        ticket(&world)
            .current_dir(project.path())
            .args(["task"])
            .args(&full)
            .arg("--allow-empty")
            .write_stdin("")
            .assert()
            .code(0)
            .stderr(is_empty());
    }
}

#[test]
fn non_utf8_stdin_errors_naming_encoding_and_offset() {
    let (world, project) = cli_sandbox("U8");
    let id = create_one(&world, &project, "Utf8 guard");
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin(b"ok bytes\xff\xfebroken".to_vec())
        .assert()
        .code(1)
        .stdout(is_empty())
        .stderr(contains("not valid UTF-8"))
        .stderr(contains("offset 8"));
}

// --- patch (TCK-0acv) -------------------------------------------------------------------

/// Wiring only (the two forms and their rules are unit-tested in
/// `task::patch`): the blocks and a diff arrive on stdin, CRLF included, the
/// stdout is the one summary line, `--json` says `patch`, and a patch that
/// does not match exits 1 with an empty stdout.
#[test]
fn patch_reads_blocks_or_a_diff_from_stdin() {
    let (world, project) = cli_sandbox("PA");
    let id = create_one(&world, &project, "Patched");
    let run = |args: &[&str], stdin: &str| {
        let mut cmd = ticket(&world);
        cmd.current_dir(project.path())
            .args(["task", &id])
            .args(args)
            .write_stdin(stdin.to_string());
        cmd
    };
    run(&["spec", "set"], "# Plan\n\n- one\n- two\n")
        .assert()
        .code(0);
    let out = stdout_of(&mut run(
        &["spec", "patch"],
        "<<<<<<< SEARCH\r\n- two\r\n=======\r\n- deux\r\n- trois\r\n>>>>>>> REPLACE\r\n",
    ));
    assert!(out.starts_with("spec: 4 → 5 lines · hash "), "{out:?}");
    assert_eq!(out.lines().count(), 1);
    let out = stdout_of(&mut run(
        &["spec", "patch", "--json"],
        "@@ -9 +9 @@\n-- one\n+- uno\n",
    ));
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["data"]["op"], "patch");
    assert_eq!(value["data"]["new_lines"], 5);
    let got = stdout_of(&mut run(&["spec", "get"], ""));
    assert_eq!(got, "# Plan\n\n- uno\n- deux\n- trois\n");
    run(&["spec", "patch"], "@@\n-- two\n+- zwei\n")
        .assert()
        .code(1)
        .stdout(is_empty())
        .stderr(contains("hunk 1 of 1 matches no place in the spec"));
    assert_eq!(stdout_of(&mut run(&["spec", "get"], "")), got);
    // The mirror holds the patched text.
    let mirror = std::fs::read_dir(project.path().join("docs/tasks"))
        .unwrap()
        .map(|entry| entry.unwrap().path().join("spec.md"))
        .find(|path| path.exists())
        .expect("spec.md");
    let mirror = std::fs::read_to_string(mirror).unwrap();
    assert!(mirror.contains("- uno\n- deux\n- trois\n"), "{mirror}");
}

// --- soft delete ----------------------------------------------------------------------

#[test]
fn soft_deleted_content_writes_refuse_but_get_works() {
    let (world, project) = cli_sandbox("DL");
    let id = create_one(&world, &project, "Doomed");
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "spec", "set"])
        .write_stdin("kept spec\n")
        .assert()
        .code(0);
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "delete"])
        .assert()
        .code(0);

    for args in [
        vec!["spec", "set"],
        vec!["spec", "append"],
        vec!["desc", "set"],
        vec!["desc", "append"],
        vec!["spec", "patch"],
        vec!["desc", "patch"],
    ] {
        let full: Vec<&str> = std::iter::once(&id[..])
            .chain(args.iter().copied())
            .collect();
        // (A patch of the text that is there; markdown for the others.)
        ticket(&world)
            .current_dir(project.path())
            .args(["task"])
            .args(&full)
            .write_stdin("@@\n-kept spec\n+late\n")
            .assert()
            .code(1)
            .stdout(is_empty())
            .stderr(contains("restore it before changing it"));
    }
    // get still returns the content (byte channel, no banner).
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "spec", "get"])
        .assert()
        .code(0)
        .stdout("kept spec\n");
}

// --- JSON envelopes ---------------------------------------------------------------------

#[test]
fn json_envelopes_for_get_set_and_append() {
    let (world, project) = cli_sandbox("JS");
    let id = create_one(&world, &project, "Json");

    let out = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["--json", "task", &id, "spec", "get"]),
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["data"]["target"], "spec");
    assert_eq!(value["data"]["content"], "");
    assert_eq!(value["data"]["hash"], doc_hash(""));

    let out = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["--json", "task", &id, "spec", "set"])
            .write_stdin("json spec\n"),
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["data"]["target"], "spec");
    assert_eq!(value["data"]["op"], "set");
    assert_eq!(value["data"]["old_lines"], 0);
    assert_eq!(value["data"]["new_lines"], 1);
    assert_eq!(value["data"]["new_hash"], doc_hash("json spec\n"));

    let out = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["--json", "task", &id, "spec", "append"])
            .write_stdin("more spec\n"),
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["data"]["op"], "append");
    assert_eq!(value["data"]["old_lines"], 1);
    assert_eq!(value["data"]["new_lines"], 3);
    assert_ne!(
        value["data"]["old_revision"], value["data"]["new_revision"],
        "revision must move on a real append"
    );

    // The DB row matches the envelope's new_* values.
    let row = ticket_row(&project, &id);
    assert_eq!(value["data"]["new_hash"], row.spec_hash);
    assert_eq!(value["data"]["new_revision"], row.revision);
    assert_eq!(row.revision, revision(&row));
}

// --- edit hint truthfulness -------------------------------------------------------------

#[test]
fn edits_non_tty_hint_points_at_a_command_that_now_exists() {
    let (world, project) = cli_sandbox("ED");
    let id = create_one(&world, &project, "Editable");
    // Non-TTY edit: exit 2, hint at `desc set` reading stdin.
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "edit"])
        .assert()
        .code(2)
        .stdout(is_empty())
        .stderr(contains("desc set"))
        .stderr(contains("reads the new description from stdin"));
    // Following the hint works — the hinted command exists and writes.
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin("written via the hint\n")
        .assert()
        .code(0)
        .stdout(contains("desc: 0 → 1 lines"));
    let got = stdout_of(
        ticket(&world)
            .current_dir(project.path())
            .args(["task", &id, "desc", "get"]),
    );
    assert_eq!(got, "written via the hint\n");
}

// --- the agreed-artifact hint (TCK-5kha) ----------------------------------------------

/// A content write that mentions a mockup on an asset-less ticket gets one
/// stderr hint and exit 0; an attached asset, an `assets/` reference or a
/// mermaid fence silences it, and so does prose without the words. The
/// JSON envelope never carries it.
#[test]
fn content_write_hints_at_attaching_a_mentioned_artifact() {
    let (world, project) = cli_sandbox("AH");
    let id = create_one(&world, &project, "Artifact hint");
    let write = |target: &str, op: &str, doc: &str| {
        let out = ticket(&world)
            .current_dir(project.path())
            .args(["task", &id, target, op])
            .write_stdin(doc.to_string())
            .assert()
            .code(0)
            .get_output()
            .clone();
        String::from_utf8(out.stderr).expect("utf8 stderr")
    };
    let expected = format!(
        "hint: the spec mentions a mockup but {id} has no assets — attach the agreed artifact: \
         ticket task {id} asset add <file> --caption \"<what was agreed, when>\"\n"
    );
    assert_eq!(write("spec", "set", "Build the agreed Mockup.\n"), expected);
    // The first matched word, as its base word, and the target document.
    let stderr = write("desc", "set", "See the diagrams, then the wireframe.\n");
    assert!(
        stderr.contains("hint: the description mentions a diagram but"),
        "{stderr}"
    );
    // Word boundaries: no hint for a longer word or plain prose.
    assert_eq!(write("spec", "set", "mockupish screenshotting\n"), "");
    assert_eq!(write("spec", "set", "Nothing visual here.\n"), "");
    // A mermaid fence already is the diagram; an `assets/` reference
    // already links an artifact.
    assert_eq!(
        write(
            "spec",
            "set",
            "The diagram:\n\n```mermaid\ngraph TD; a-->b\n```\n"
        ),
        ""
    );
    assert_eq!(
        write("spec", "set", "The [mockup](assets/m.html) is agreed.\n"),
        ""
    );
    // The JSON channel is untouched: the hint stays on stderr.
    let out = ticket(&world)
        .current_dir(project.path())
        .args(["--json", "task", &id, "spec", "set"])
        .write_stdin("Build the agreed mockup.\n")
        .assert()
        .code(0)
        .get_output()
        .clone();
    assert!(!String::from_utf8_lossy(&out.stdout).contains("hint"));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("hint: the spec mentions a mockup"));
    // Once one asset exists, the same write is silent.
    let source = project.path().join("m.html");
    std::fs::write(&source, "<!doctype html><p>m</p>").unwrap();
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "asset", "add", source.to_str().unwrap()])
        .assert()
        .code(0);
    assert_eq!(write("spec", "append", "Build the agreed mockup.\n"), "");
}
