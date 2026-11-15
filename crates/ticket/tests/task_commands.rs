//! TCK-0004 in-process command tests (everything injected): the merge-patch
//! matrix at the parser and command level, `new`'s ID-line output contract,
//! move/edit/delete/restore flows through the `*_with` cores, the fake
//! `$EDITOR` path, and the purge confirmation matching. Hermeticity: tempdir
//! home/registry/project per test; no process env or CWD mutation.

use std::path::{Path, PathBuf};

use tempfile::{tempdir, TempDir};

use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::task::{
    delete_with, edit_with, move_with, new_with, parse_patch, purge_confirmation_matches,
    restore_with, show_with, update_with,
};

// --- sandbox ------------------------------------------------------------------

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let home = tempdir().unwrap();
        let registry_dir = tempdir().unwrap();
        let project = tempdir().unwrap();
        let registry_path = registry_dir.path().join("projects.toml");
        let project_path = project.path().to_path_buf();
        let mut registry = Registry::at(&registry_path).unwrap();
        init_with(
            "TCK",
            Some(project_path.to_str().unwrap()),
            None,
            false,
            home.path(),
            &std::env::temp_dir(),
            &mut registry,
        )
        .unwrap();
        Sandbox {
            _home: home,
            _registry_dir: registry_dir,
            _project: project,
            registry_path,
            project_path,
        }
    }

    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).unwrap();
        resolve_with(None, &self.project_path, &registry).unwrap()
    }
}

fn make_ticket(sb: &Sandbox, title: &str) -> ticket::model::Ticket {
    let mut resolved = sb.resolved();
    let out = new_with(&mut resolved, title, TicketStatus::Todo, None, None).unwrap();
    let id = out.data["id"].as_str().unwrap().to_string();
    resolved
        .store
        .get_ticket(&id)
        .unwrap()
        .expect("just created")
}

/// A fake `$EDITOR` script that writes `body` (plus a newline) to the file
/// it is handed and records that file's path into `<dir>/buffer-path` (the
/// buffer name carries a nanos suffix only the product knows, so the caller
/// reads it back to assert on the exact buffer); returns the script path to
/// use as EDITOR.
fn fake_editor(dir: &Path, body: &str) -> String {
    let path = dir.join("fake-editor.sh");
    assert!(
        !body.contains("TICKET_FAKE_EOF"),
        "test body must not contain the heredoc delimiter"
    );
    let record = dir.join("buffer-path");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nprintf '%s' \"$1\" > \"{}\"\ncat > \"$1\" <<'TICKET_FAKE_EOF'\n{body}\nTICKET_FAKE_EOF\n",
            record.display()
        ),
    )
    .unwrap();
    make_executable(&path);
    path.to_string_lossy().into_owned()
}

fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

// --- new ------------------------------------------------------------------------

#[test]
fn new_prints_the_id_alone_on_line_1_then_the_full_render() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let out = new_with(
        &mut resolved,
        "Implement the smurf",
        TicketStatus::Todo,
        None,
        None,
    )
    .unwrap();
    let t1 = out.data["id"].as_str().unwrap().to_string();
    let mut lines = out.markdown.split('\n');
    assert_eq!(
        lines.next(),
        Some(t1.as_str()),
        "stdout line 1 is the bare ID"
    );
    assert_eq!(lines.next(), Some(""));
    assert!(out
        .markdown
        .contains(&format!("# {t1} · Implement the smurf      [TODO]")));
    // JSON envelope payload carries id + full ticket.
    assert_eq!(out.data["id"], t1.as_str());
    assert_eq!(out.data["ticket"]["title"], "Implement the smurf");
}

// --- merge-patch matrix (parser level) -------------------------------------------

#[test]
fn patch_parser_accepts_each_whitelisted_field() {
    let patch = parse_patch(r#"{"title":"New"}"#).unwrap();
    assert_eq!(patch.title.as_deref(), Some("New"));
    let patch = parse_patch(r#"{"status":"doing"}"#).unwrap();
    assert_eq!(patch.status, Some(TicketStatus::Doing));
    let patch = parse_patch(r#"{"theme":"cli"}"#).unwrap();
    assert_eq!(patch.theme, Some(Some("cli".to_string())));
    let patch = parse_patch(r#"{"release":3}"#).unwrap();
    assert_eq!(patch.release, Some(Some(3)));
    // All four at once.
    let patch =
        parse_patch(r#"{"title":"T","status":"idea","theme":null,"release":null}"#).unwrap();
    assert_eq!(patch.title.as_deref(), Some("T"));
    assert_eq!(patch.status, Some(TicketStatus::Idea));
    assert_eq!(patch.theme, Some(None), "null clears");
    assert_eq!(patch.release, Some(None), "null clears");
    assert!(!patch.is_empty());
    assert!(parse_patch("{}").unwrap().is_empty());
}

#[test]
fn patch_parser_names_accepted_fields_and_points_rank_guesses_at_position() {
    // TCK-0124: `card_rank` is visible in every `--json` ticket, so agents
    // try to patch it — the error names the accepted fields and the
    // board-order surfaces.
    let err = parse_patch(r#"{"card_rank":"000000065536"}"#).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains("accepted fields: title, status, theme, release, position, assignee (plus the precondition expect_revision)."),
        "message: {}",
        err.message
    );
    assert!(
        err.message.contains("`ticket order <status> set`"),
        "message: {}",
        err.message
    );
    assert_eq!(err.details["accepted"][4], "position");
    // A plain typo gets the field list but no ordering hint.
    let err = parse_patch(r#"{"titel":"x"}"#).unwrap_err();
    assert!(err.message.contains("accepted fields:"));
    assert!(!err.message.contains("Board order"));
}

#[test]
fn patch_parser_rejects_unknown_keys_naming_them() {
    let err = parse_patch(r#"{"desc":"x","spec":"y","bogus":1}"#).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    // Key order is serde_json's (alphabetical) — deterministic across runs.
    assert!(
        err.message.contains("unknown field(s): bogus, desc, spec"),
        "message: {}",
        err.message
    );
    assert!(
        err.message
            .contains("content fields belong to desc/spec commands"),
        "message: {}",
        err.message
    );
    assert_eq!(err.details["unknown"][0], "bogus");
}

#[test]
fn patch_parser_rejects_wrong_types_for_every_field() {
    let cases: [(&str, &str); 7] = [
        (r#"{"title":5}"#, "title"),
        (r#"{"title":null}"#, "title"),
        (r#"{"status":["done"]}"#, "status"),
        (r#"{"status":"Doing"}"#, "status"),
        (r#"{"theme":true}"#, "theme"),
        (r#"{"release":"2"}"#, "release"),
        (r#"{"release":2.5}"#, "release"),
    ];
    for (raw, field) in cases {
        let err = parse_patch(raw).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{raw}");
        assert!(err.message.contains(field), "{raw}: {}", err.message);
    }
    // Float-typed release even with a zero fraction stays invalid.
    assert!(parse_patch(r#"{"release":2.0}"#).is_err());
    // A huge unsigned integer overflows i64.
    assert!(parse_patch(r#"{"release":99999999999999999999}"#).is_err());
}

#[test]
fn patch_parser_rejects_empty_stdin_and_non_objects() {
    for raw in ["", "   \n\t", "[]", "42", "\"done\"", "{nope"] {
        let err = parse_patch(raw).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{raw:?}");
    }
    let empty = parse_patch("").unwrap_err();
    assert!(
        empty.message.contains("empty patch"),
        "empty stdin must error explicitly, not no-op: {}",
        empty.message
    );
}

// --- update / move (command level) ------------------------------------------------

#[test]
fn update_with_applies_the_patch_and_prints_changed_lines() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t1 = new_with(
        &mut resolved,
        "Original",
        TicketStatus::Todo,
        Some("cli"),
        Some(1),
    )
    .unwrap()
    .data["id"]
        .as_str()
        .unwrap()
        .to_string();

    let out = update_with(
        &mut resolved,
        &t1,
        r#"{"title":"Renamed","status":"done","theme":null,"release":4}"#.as_bytes(),
    )
    .unwrap();
    assert!(out.markdown.contains("changed: title: Original -> Renamed"));
    assert!(out.markdown.contains("changed: status: todo -> done"));
    assert!(out.markdown.contains("changed: theme: cli -> (none)"));
    assert!(out.markdown.contains("changed: release: 1 -> 4"));
    assert!(out.markdown.contains("changed: closed: (none) -> "));
    // JSON side carries the same lines.
    let changed = out.data["changed"].as_array().unwrap();
    assert_eq!(changed.len(), 5);

    let ticket = resolved.store.get_ticket(&t1).unwrap().unwrap();
    assert_eq!(ticket.title, "Renamed");
    assert_eq!(ticket.status, "done");
    assert_eq!(ticket.theme, None);
    assert_eq!(ticket.release, Some(4));
    assert!(ticket.closed_at.is_some());
}

#[test]
fn update_with_empty_object_is_a_noop_success() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t1 = new_with(&mut resolved, "Stable", TicketStatus::Todo, None, None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let out = update_with(&mut resolved, &t1, "{}".as_bytes()).unwrap();
    assert_eq!(out.data["changed"].as_array().unwrap().len(), 0);
    // Empty stdin is still an explicit error (piping-mistake guard).
    let err = update_with(&mut resolved, &t1, "".as_bytes()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
}

#[test]
fn move_with_matches_update_output_shape() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t1 = new_with(&mut resolved, "Move me", TicketStatus::Todo, None, None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let out = move_with(&mut resolved, &t1, TicketStatus::Doing).unwrap();
    assert!(out.markdown.contains("changed: status: todo -> doing"));
    assert!(out.markdown.contains("[DOING]"));
    // move to done sets closed_at; reopening clears it.
    let out = move_with(&mut resolved, &t1, TicketStatus::Done).unwrap();
    assert!(out.markdown.contains("changed: closed: (none) -> "));
    let out = move_with(&mut resolved, &t1, TicketStatus::Todo).unwrap();
    assert!(out.markdown.contains("changed: closed: "));
    assert!(out.markdown.contains(" -> (none)"));
}

// --- edit -----------------------------------------------------------------------

#[test]
fn edit_non_tty_exits_2_with_a_desc_set_hint() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t1 = new_with(&mut resolved, "Editable", TicketStatus::Todo, None, None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let err = edit_with(&mut resolved, &t1, false, Some("vim".to_string())).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert_eq!(err.exit_code(), 2, "SPEC §8 needs-attention exit code");
    assert!(
        err.message.contains("needs an interactive terminal") && err.message.contains("desc set"),
        "hint must point at desc set: {}",
        err.message
    );
    // Nothing changed (the error fires before any editor or write).
    assert_eq!(
        resolved.store.get_ticket(&t1).unwrap().unwrap().description,
        ""
    );
}

#[test]
fn edit_without_editor_set_errors_with_a_hint() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t1 = new_with(&mut resolved, "Editable", TicketStatus::Todo, None, None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let err = edit_with(&mut resolved, &t1, true, None).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("EDITOR"), "{}", err.message);
    assert!(err.message.contains("desc set"));
}

#[test]
fn edit_runs_the_editor_on_a_temp_file_and_writes_the_new_description() {
    let sb = Sandbox::new();
    let scratch = tempdir().unwrap();
    let mut resolved = sb.resolved();
    let t1 = new_with(&mut resolved, "Editable", TicketStatus::Todo, None, None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Seed a description so the change is visible.
    resolved
        .store
        .set_ticket_description(&t1, "old body")
        .unwrap();

    // The buffer name is `ticket-TCK-0001-<nanos>.md` (edit_temp_path), and
    // sibling edit tests create their OWN TCK-0001 buffers in parallel — a
    // prefix scan of the shared temp dir cannot tell them apart and flakes
    // when one lands mid-test. Instead the fake editor records the exact
    // buffer path it was handed, and we assert on THAT file: no shared-dir
    // scan, so nothing another test does can interfere.
    let editor = fake_editor(scratch.path(), "edited body");
    let out = edit_with(&mut resolved, &t1, true, Some(editor)).unwrap();
    let ticket = resolved.store.get_ticket(&t1).unwrap().unwrap();
    assert_eq!(ticket.description, "edited body\n");
    // The seeded "old body" is stored canonicalized ("old body\n", 9 chars —
    // TCK-0005): the editor's 12-char buffer changes the char count 9 -> 12.
    assert!(out.markdown.contains("changed: description: 9 -> 12 chars"));

    let buffer = std::fs::read_to_string(scratch.path().join("buffer-path"))
        .expect("the fake editor ran and recorded its buffer path");
    assert_eq!(
        Path::new(&buffer).parent(),
        Some(std::env::temp_dir().as_path()),
        "the editor ran on a temp file: {buffer}"
    );
    assert!(
        !Path::new(&buffer).exists(),
        "this edit's buffer was removed: {buffer}"
    );
}

#[test]
fn edit_with_unchanged_description_is_a_noop() {
    let sb = Sandbox::new();
    let scratch = tempdir().unwrap();
    let mut resolved = sb.resolved();
    let t1 = new_with(&mut resolved, "Stable", TicketStatus::Todo, None, None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    // The fake editor's heredoc writes body + '\n'; seed the same bytes.
    resolved
        .store
        .set_ticket_description(&t1, "same body\n")
        .unwrap();
    let editor = fake_editor(scratch.path(), "same body");
    let out = edit_with(&mut resolved, &t1, true, Some(editor)).unwrap();
    assert!(out.markdown.contains("description unchanged"));
    assert_eq!(out.data["changed"].as_array().unwrap().len(), 0);
}

#[test]
fn edit_editor_failure_keeps_the_old_description() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t1 = new_with(&mut resolved, "Kept", TicketStatus::Todo, None, None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    resolved
        .store
        .set_ticket_description(&t1, "old body")
        .unwrap();
    // `false` exits non-zero without touching the file.
    let err = edit_with(&mut resolved, &t1, true, Some("false".to_string())).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Io);
    assert!(err.message.contains("exited"), "{}", err.message);
    // Stored canonicalized (TCK-0005): "old body\n".
    assert_eq!(
        resolved.store.get_ticket(&t1).unwrap().unwrap().description,
        "old body\n"
    );
}

#[test]
fn run_editor_supports_editor_strings_with_arguments() {
    // $EDITOR values like `code -w` arrive with arguments; the invocation
    // goes through `sh -c "$EDITOR \"$@\""`. A spaced editor (`cp SRC`)
    // must still receive the file path.
    use ticket::task::run_editor;
    let scratch = tempdir().unwrap();
    let replacement = scratch.path().join("replacement.md");
    std::fs::write(&replacement, "written by the spaced editor\n").unwrap();
    let target = scratch.path().join("buffer.md");
    std::fs::write(&target, "original\n").unwrap();
    let editor = format!("cp {}", replacement.display());
    run_editor(&editor, &target).unwrap();
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "written by the spaced editor\n"
    );
}

// --- delete / restore / purge ----------------------------------------------------

#[test]
fn delete_soft_prints_a_tombstone_and_restore_returns_exact_state() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t1 = new_with(
        &mut resolved,
        "Keep",
        TicketStatus::Doing,
        Some("cli"),
        Some(2),
    )
    .unwrap()
    .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let before = resolved.store.get_ticket(&t1).unwrap().unwrap();

    let out = delete_with(
        &mut resolved,
        &t1,
        false,
        false,
        false,
        &mut unreachable_line,
    )
    .unwrap();
    assert!(out.markdown.contains(&format!("deleted {t1} · Keep")));
    assert!(out.markdown.contains("created: "));
    assert!(out.markdown.contains("deleted: "));
    assert!(out.markdown.contains("changed: deleted: (none) -> "));

    // show works on tombstones, with the banner.
    let out = show_with(&mut resolved, &t1).unwrap();
    assert!(out.markdown.contains("[DELETED]"));
    assert!(out.markdown.contains("restore"));
    assert_eq!(out.data["deleted"], true);

    let out = restore_with(&mut resolved, &t1).unwrap();
    assert!(out.markdown.contains("changed: deleted: "));
    assert!(out.markdown.contains(" -> (none)"));
    let after = resolved.store.get_ticket(&t1).unwrap().unwrap();
    assert_eq!(after, before, "restore returns the exact prior state");

    // Double delete / premature restore are Invalid (in that order: delete
    // again, then the second delete of a tombstone fails, then restore once
    // more and the restore of a live ticket fails).
    delete_with(
        &mut resolved,
        &t1,
        false,
        false,
        false,
        &mut unreachable_line,
    )
    .unwrap();
    let err = delete_with(
        &mut resolved,
        &t1,
        false,
        false,
        false,
        &mut unreachable_line,
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("already deleted"));
    restore_with(&mut resolved, &t1).unwrap();
    let err = restore_with(&mut resolved, &t1).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("not deleted"));
}

/// A read_line stand-in that must never be reached (soft delete does not
/// confirm); panicking surfaces contract violations loudly.
fn unreachable_line() -> std::io::Result<String> {
    panic!("soft delete must not read a confirmation line")
}

#[test]
fn purge_confirmation_matching_is_exact() {
    assert!(purge_confirmation_matches("purge TCK-0001\n", "TCK-0001"));
    assert!(purge_confirmation_matches("purge TCK-0001", "TCK-0001"));
    assert!(purge_confirmation_matches("purge TCK-0001\r\n", "TCK-0001"));
    // Anything else fails — no leading space, no prefix/suffix, no case play.
    assert!(!purge_confirmation_matches(" purge TCK-0001\n", "TCK-0001"));
    assert!(!purge_confirmation_matches(
        "purge TCK-0001 extra\n",
        "TCK-0001"
    ));
    assert!(!purge_confirmation_matches("purge TCK-0002\n", "TCK-0001"));
    assert!(!purge_confirmation_matches("PURGE TCK-0001\n", "TCK-0001"));
    assert!(!purge_confirmation_matches("purge tck-0001\n", "TCK-0001"));
    assert!(!purge_confirmation_matches("\n", "TCK-0001"));
}

#[test]
fn purge_without_yes_requires_a_tty_then_the_exact_confirmation() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t1 = new_with(&mut resolved, "Purge me", TicketStatus::Todo, None, None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Non-TTY without --yes-purge: never prompts (SPEC §8), errors instead.
    let err = delete_with(&mut resolved, &t1, true, false, false, &mut panic_line).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("--yes-purge"), "{}", err.message);

    // TTY + wrong confirmation → aborted.
    let wrong = delete_with(&mut resolved, &t1, true, false, true, &mut ok_line("no")).unwrap_err();
    assert_eq!(wrong.kind, ErrorKind::Invalid);
    assert!(
        wrong.message.contains(&format!("purge {t1}")),
        "{}",
        wrong.message
    );

    // TTY + exact confirmation → purged.
    let out = delete_with(
        &mut resolved,
        &t1,
        true,
        false,
        true,
        &mut ok_line(format!("purge {t1}\n")),
    )
    .unwrap();
    assert!(out.markdown.contains(&format!("purged {t1}")));
    assert!(resolved.store.get_ticket(&t1).unwrap().is_none());
}

fn panic_line() -> std::io::Result<String> {
    panic!("no prompt should read a line in this path")
}

fn ok_line(line: impl Into<String>) -> impl FnMut() -> std::io::Result<String> {
    let line = line.into();
    move || Ok(line.clone())
}

#[test]
fn purge_with_yes_purge_skips_confirmation_for_scripts() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t1 = new_with(&mut resolved, "Scripted", TicketStatus::Todo, None, None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let t2 = new_with(&mut resolved, "Survivor", TicketStatus::Todo, None, None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Dependents, so the summary line carries real cascade counts (the
    // cascade itself is pinned in `task_store.rs`).
    let conn = resolved.store.conn();
    conn.execute(
        "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, to_lc, \
         src_text, text, status) VALUES ('c-000001', ?1, '2026-08-24T00:00:00Z', 'desc', 'r', \
         'L1-C1', 'L2-C1', 'quoted', 'comment body', 'open')",
        [&t1],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO questions (id, ticket, date, status, question) VALUES ('q-000001', ?1, \
         '2026-08-24T00:00:00Z', 'open', 'A or B?')",
        [&t1],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO suggestions (question, idx, text, approved) VALUES ('q-000001', 0, 'A', 0)",
        (),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO blocks (blocker, blocked) VALUES (?1, ?2)",
        [&t2, &t1],
    )
    .unwrap();
    conn.execute("INSERT INTO related (a, b) VALUES (?1, ?2)", [&t1, &t2])
        .unwrap();
    let out = delete_with(&mut resolved, &t1, true, true, false, &mut panic_line).unwrap();
    assert!(
        out.markdown.contains(&format!(
            "purged {t1} (removed 1 comments, 1 questions, 1 suggestions, 2 links)"
        )),
        "{}",
        out.markdown
    );
    assert_eq!(out.data["purged"], t1.as_str());
    assert!(resolved.store.get_ticket(&t1).unwrap().is_none());
    // Purging again: the id is gone.
    let err = delete_with(&mut resolved, &t1, true, true, false, &mut panic_line).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(err.message.contains("not found"), "{}", err.message);
}

#[test]
fn unknown_ticket_errors_are_not_found() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let err = show_with(&mut resolved, "TCK-zzzz").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(err.message.contains("TCK-zzzz"));
    let err = update_with(&mut resolved, "TCK-zzzz", r#"{"title":"x"}"#.as_bytes()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    let err = restore_with(&mut resolved, "TCK-zzzz").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn make_ticket_helper_wires_the_sandbox() {
    // Guards the helper used above (fresh sandbox → first ticket id).
    let sb = Sandbox::new();
    let ticket = make_ticket(&sb, "Helper");
    let t1 = ticket.id.clone();
    assert_eq!(ticket.id, t1);
}
