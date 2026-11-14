//! TCK-0006 end-to-end tests through the real binary (real exit codes):
//! byte-exact set→get round-trips for tricky markdown, bare `desc` = get,
//! append separation, the empty-input / non-UTF-8 guards, `--allow-empty`,
//! soft-delete semantics, JSON envelopes, the exact summary line, and the
//! truthfulness of `edit`'s non-TTY hint now that `desc set` exists.
//! Hermeticity: `$TICKET_REGISTRY` at a tempdir, tempdir projects (the
//! `task_cli.rs` convention).

use assert_cmd::Command;
use predicates::str::{contains, is_empty};
use rusqlite::Connection;
use tempfile::{tempdir, TempDir};

use ticket::hashes::{doc_hash, revision};
use ticket::model::Ticket;

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        // TCK-0137: hermetic actor (no developer git identity).
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("TICKET_ACTOR")
        .env_remove("TICKET_PROJECT");
    cmd
}

fn sandbox(shortcode: &str) -> (TempDir, TempDir) {
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["init", shortcode])
        .assert()
        .code(0);
    (registry, project)
}

fn create_one(registry: &TempDir, project: &TempDir, title: &str) -> String {
    let out = ticket(registry)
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
             status_changed_at, status_history FROM tickets WHERE id = ?1",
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
                    revision: r.get(11)?,
                    description: r.get(12)?,
                    spec: r.get(13)?,
                    deleted_at: r.get(14)?,
                    assignee: None,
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

// --- byte-exact round-trips --------------------------------------------------------

#[test]
fn spec_set_get_round_trips_tricky_markdown_byte_exactly() {
    let (registry, project) = sandbox("RT");
    let id = create_one(&registry, &project, "Round trip");

    // Code fences containing backticks-in-prose, CRLF, no trailing newline,
    // unicode, and a very long line — the spec's tricky matrix.
    let raw = "Intro with `ticks`:\r\n\r\n```rust\r\nfn main() {\r\n    \
               println!(\"\\`\");\r\n}\r\n```\r\n";
    let expected = "Intro with `ticks`:\n\n```rust\nfn main() {\n    \
                    println!(\"\\`\");\n}\n```\n";
    let out = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "spec", "set"])
            .write_stdin(raw),
    );
    // The write printed exactly one line: the summary.
    assert_eq!(out.lines().count(), 1, "summary only: {out:?}");
    assert!(out.starts_with(&format!("spec: 0 → {} lines · hash ", 7)));

    let got = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "spec", "get"]),
    );
    assert_eq!(
        got, expected,
        "stored bytes verbatim after canonicalization"
    );

    // No-trailing-newline form re-sets to the same canonical doc: the store
    // no-ops on canonical equality, so the summary shows identical values
    // (prefix pairs equal — truncation widths still visible).
    let before_noop = ticket_row(&project, &id);
    let out = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "spec", "set"])
            .write_stdin(expected.strip_suffix('\n').unwrap()),
    );
    let expected_noop = format!(
        "spec: 7 → 7 lines · hash {h}→{h} · rev {r}→{r}\n",
        h = &before_noop.spec_hash[..4],
        r = &before_noop.revision[..8],
    );
    assert_eq!(out, expected_noop, "canonical-equality no-op summary");
    let after_noop = ticket_row(&project, &id);
    assert_eq!(after_noop, before_noop, "no write, no modified_at bump");

    // Unicode + very long line through the binary.
    let unicode_and_long = format!("Ünïcödé — 汉字 🎫\n{}\n", "y".repeat(80_000));
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin(unicode_and_long.clone())
        .assert()
        .code(0);
    let got = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "desc"]),
    );
    assert_eq!(got, unicode_and_long);

    // DB hash == independent doc hash of the stored canonical bytes.
    let row = ticket_row(&project, &id);
    assert_eq!(row.desc_hash, doc_hash(&row.description));
    assert_eq!(row.spec_hash, doc_hash(&row.spec));
    assert_eq!(row.revision, revision(&row));
}

#[test]
fn bare_desc_equals_desc_get() {
    let (registry, project) = sandbox("BG");
    let id = create_one(&registry, &project, "Bare get");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin("body line\n")
        .assert()
        .code(0);
    let bare = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "desc"]),
    );
    let get = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "desc", "get"]),
    );
    assert_eq!(bare, "body line\n");
    assert_eq!(bare, get, "bare desc is desc get");
}

// --- summary line exactness --------------------------------------------------------

#[test]
fn the_summary_line_is_spec_exact_with_truncated_prefixes() {
    let (registry, project) = sandbox("SM");
    let id = create_one(&registry, &project, "Summary");
    let before = ticket_row(&project, &id);

    let out = stdout_of(
        ticket(&registry)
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
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "desc", "set"])
            .write_stdin("single line\n"),
    );
    assert!(out.starts_with("desc: 0 → 1 lines · hash "), "{out:?}");
}

// --- append --------------------------------------------------------------------------

#[test]
fn append_separates_with_one_blank_line_and_keeps_fences() {
    let (registry, project) = sandbox("AP");
    let id = create_one(&registry, &project, "Append");

    // Append onto an empty document = set.
    let out = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "spec", "append"])
            .write_stdin("## Plan\n\n```rust\nfn a() {}\n```\n"),
    );
    assert!(out.starts_with("spec: 0 → 5 lines"), "{out:?}");

    // Append a second fenced block: blank line between, fences intact.
    let out = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "spec", "append"])
            .write_stdin("## Later\n\n```text\nplain\n```\n"),
    );
    assert!(out.starts_with("spec: 5 → 11 lines"), "{out:?}");
    let got = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "spec", "get"]),
    );
    assert_eq!(
        got,
        "## Plan\n\n```rust\nfn a() {}\n```\n\n## Later\n\n```text\nplain\n```\n"
    );

    // Appending again never glues lines together.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "spec", "append"])
        .write_stdin("tail\n")
        .assert()
        .code(0);
    let got = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "spec", "get"]),
    );
    assert!(got.ends_with("```\n\ntail\n"), "{got:?}");
}

// --- guards --------------------------------------------------------------------------

#[test]
fn empty_stdin_errors_with_allow_empty_hint_and_the_flag_clears() {
    let (registry, project) = sandbox("EM");
    let id = create_one(&registry, &project, "Empty guard");

    for args in [
        vec!["desc", "set"],
        vec!["spec", "set"],
        vec!["desc", "append"],
        vec!["spec", "append"],
    ] {
        let full: Vec<&str> = std::iter::once(&id[..])
            .chain(args.iter().copied())
            .collect();
        ticket(&registry)
            .current_dir(project.path())
            .args(["task"])
            .args(&full)
            .write_stdin("")
            .assert()
            .code(1)
            .stdout(is_empty())
            .stderr(contains("empty input on stdin"))
            .stderr(contains("--allow-empty"));
    }

    // Seed content, then clear via --allow-empty.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "spec", "set"])
        .write_stdin("two\nlines\n")
        .assert()
        .code(0);
    let out = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "spec", "set", "--allow-empty"])
            .write_stdin(""),
    );
    assert!(out.starts_with("spec: 2 → 0 lines"), "{out:?}");
    let row = ticket_row(&project, &id);
    assert_eq!(row.spec, "");
    assert_eq!(row.spec_hash, doc_hash(""));

    // Append with --allow-empty and empty input: no-op, still exit 0.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "spec", "append", "--allow-empty"])
        .write_stdin("")
        .assert()
        .code(0)
        .stdout(contains("spec: 0 → 0 lines"));
}

#[test]
fn non_utf8_stdin_errors_naming_encoding_and_offset() {
    let (registry, project) = sandbox("U8");
    let id = create_one(&registry, &project, "Utf8 guard");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin(b"ok bytes\xff\xfebroken".to_vec())
        .assert()
        .code(1)
        .stdout(is_empty())
        .stderr(contains("not valid UTF-8"))
        .stderr(contains("offset 8"));
    // Nothing written.
    assert_eq!(ticket_row(&project, &id).description, "");
}

// --- soft delete ----------------------------------------------------------------------

#[test]
fn soft_deleted_content_writes_refuse_but_get_works() {
    let (registry, project) = sandbox("DL");
    let id = create_one(&registry, &project, "Doomed");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "spec", "set"])
        .write_stdin("kept spec\n")
        .assert()
        .code(0);
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "delete"])
        .assert()
        .code(0);

    for args in [
        vec!["spec", "set"],
        vec!["spec", "append"],
        vec!["desc", "set"],
        vec!["desc", "append"],
    ] {
        let full: Vec<&str> = std::iter::once(&id[..])
            .chain(args.iter().copied())
            .collect();
        ticket(&registry)
            .current_dir(project.path())
            .args(["task"])
            .args(&full)
            .write_stdin("late\n")
            .assert()
            .code(1)
            .stdout(is_empty())
            .stderr(contains("restore it before changing it"));
    }
    // get still returns the content (byte channel, no banner).
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "spec", "get"])
        .assert()
        .code(0)
        .stdout("kept spec\n");
}

// --- JSON envelopes ---------------------------------------------------------------------

#[test]
fn json_envelopes_for_get_set_and_append() {
    let (registry, project) = sandbox("JS");
    let id = create_one(&registry, &project, "Json");

    let out = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["--json", "task", &id, "spec", "get"]),
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["data"]["target"], "spec");
    assert_eq!(value["data"]["content"], "");
    assert_eq!(value["data"]["hash"], doc_hash(""));

    let out = stdout_of(
        ticket(&registry)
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
        ticket(&registry)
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
    let (registry, project) = sandbox("ED");
    let id = create_one(&registry, &project, "Editable");
    // Non-TTY edit: exit 2, hint at `desc set` reading stdin.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "edit"])
        .assert()
        .code(2)
        .stdout(is_empty())
        .stderr(contains("desc set"))
        .stderr(contains("reads the new description from stdin"));
    // Following the hint works — the hinted command exists and writes.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin("written via the hint\n")
        .assert()
        .code(0)
        .stdout(contains("desc: 0 → 1 lines"));
    let got = stdout_of(
        ticket(&registry)
            .current_dir(project.path())
            .args(["task", &id, "desc", "get"]),
    );
    assert_eq!(got, "written via the hint\n");
}
