//! TCK-0011 tests through the real binary: the hand-edit survival probes
//! (every mutation commits to the DB, leaves the file bytes untouched,
//! prints the spec-exact warning on stderr and exits 2 — JSON mode keeps
//! the ok:true envelope with a `warnings` array), the audit report bytes
//! and exit codes (0 clean / 2 drift / 1 for the M2 conflict flags),
//! `--repair` behavior, extra-directory detection, and rename-under-drift.

use assert_cmd::Command;
use predicates::str::contains;
use rusqlite::Connection;
use tempfile::{tempdir, TempDir};

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        .env_remove("TICKET_PROJECT")
        .env_remove("TICKET_TEST_POISON_MIRROR");
    cmd
}

/// Fresh registry + initialized project.
fn sandbox() -> (TempDir, TempDir) {
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["init", "TCK"])
        .assert()
        .code(0);
    (registry, project)
}

fn new_ticket(registry: &TempDir, project: &TempDir, title: &str) -> String {
    let out = ticket(registry)
        .current_dir(project.path())
        .args(["task", "new", title])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out)
        .expect("utf8")
        .lines()
        .next()
        .expect("id line")
        .to_string()
}

fn task_dir(project: &TempDir) -> std::path::PathBuf {
    project.path().join("docs/tasks")
}

/// The single `<id>-*` mirror directory.
fn owned_dir(project: &TempDir, id: &str) -> std::path::PathBuf {
    let prefix = format!("{id}-");
    let mut names: Vec<String> = std::fs::read_dir(task_dir(project))
        .expect("read task dir")
        .flatten()
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with(&prefix) && entry.path().is_dir()
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 1, "one dir for {id}: {names:?}");
    task_dir(project).join(&names[0])
}

fn db(project: &TempDir) -> Connection {
    Connection::open(project.path().join(".ticket").join("ticket.db")).unwrap()
}

/// One scalar off the tickets row (CAST keeps every column type readable
/// as text; NULL reads as the empty string).
fn ticket_column(project: &TempDir, id: &str, column: &str) -> String {
    db(project)
        .query_row(
            &format!("SELECT COALESCE(CAST({column} AS TEXT), '') FROM tickets WHERE id = ?1"),
            [id],
            |row| row.get(0),
        )
        .unwrap()
}

/// The spec-exact warning for a file, with the `warning: ` prefix the
/// markdown emitter adds.
fn warning_line(rel_path: &str) -> String {
    format!(
        "warning: mirror drift: {rel_path} was modified outside ticket (or deleted); not \
         overwritten. Resolve with `ticket sync`."
    )
}

// --- hand-edit survival probes ---------------------------------------------------

/// Probe one mutating command against a hand-edited ticket.md: the DB row
/// must change, the file bytes must not, the exact warning must hit
/// stderr, stdout must still carry the command's output, exit code 2.
#[allow(clippy::too_many_arguments)] // a probe table row, not an API
fn assert_drift_survival(
    registry: &TempDir,
    project: &TempDir,
    id: &str,
    args: &[&str],
    stdin: Option<&str>,
    db_column: &str,
    db_before: &str,
    db_after: &str,
) {
    let rel = format!("docs/tasks/{id}-Hand_Edited/ticket.md");
    let file = owned_dir(project, id).join("ticket.md");
    let hand_edit = b"---\nid: hand\n---\n\nHAND EDIT, DO NOT TOUCH\n";
    std::fs::write(&file, hand_edit).expect("hand edit");
    assert_eq!(ticket_column(project, id, db_column), db_before);

    let mut cmd = ticket(registry);
    cmd.current_dir(project.path())
        .args(["task", id])
        .args(args);
    if let Some(payload) = stdin {
        cmd.write_stdin(payload);
    }
    cmd.assert()
        .code(2)
        .stderr(contains(warning_line(&rel)))
        .stdout(contains(id)); // the mutation's own output still prints

    assert_eq!(
        ticket_column(project, id, db_column),
        db_after,
        "DB committed"
    );
    assert_eq!(
        std::fs::read(&file).unwrap(),
        hand_edit,
        "file bytes untouched"
    );
}

#[test]
fn hand_edit_survives_update_move_link_and_desc_set() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Hand edited");

    // update (metadata)
    assert_drift_survival(
        &registry,
        &project,
        &id,
        &["update"],
        Some(r#"{"release":3}"#),
        "release",
        "",
        "3",
    );
    // move (status)
    assert_drift_survival(
        &registry,
        &project,
        &id,
        &["move", "doing"],
        None,
        "status",
        "todo",
        "doing",
    );
    // desc set (content)
    let file = owned_dir(&project, &id).join("ticket.md");
    let mut cmd = ticket(&registry);
    cmd.current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin("Fresh description.\n")
        .assert()
        .code(2)
        .stderr(contains(warning_line(&format!(
            "docs/tasks/{id}-Hand_Edited/ticket.md"
        ))));
    let desc: String = db(&project)
        .query_row(
            "SELECT description FROM tickets WHERE id = ?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(desc, "Fresh description.\n", "content write committed");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        b"---\nid: hand\n---\n\nHAND EDIT, DO NOT TOUCH\n",
        "still the hand edit"
    );

    // link add (touches both endpoints; drift warning for ours, the other
    // side still regenerates — `related` renders on both endpoints)
    let other = new_ticket(&registry, &project, "Link partner");
    let mut cmd = ticket(&registry);
    cmd.current_dir(project.path())
        .args(["task", &id, "link", "add", "related", &other])
        .assert()
        .code(2)
        .stderr(contains(warning_line(&format!(
            "docs/tasks/{id}-Hand_Edited/ticket.md"
        ))))
        .stdout(contains("link added"));
    let related: i64 = db(&project)
        .query_row("SELECT COUNT(*) FROM related", [], |row| row.get(0))
        .unwrap();
    assert_eq!(related, 1, "edge committed");
    // The clean endpoint's file was regenerated with the new link.
    let partner_md =
        std::fs::read_to_string(owned_dir(&project, &other).join("ticket.md")).unwrap();
    assert!(
        partner_md.contains(&format!("related: [{id}]")),
        "{partner_md}"
    );
    assert_eq!(
        std::fs::read(&file).unwrap(),
        b"---\nid: hand\n---\n\nHAND EDIT, DO NOT TOUCH\n",
        "hand edit survived all four mutations"
    );
}

/// JSON mode under drift: ok:true envelope with a `warnings` array naming
/// the file and suggesting `ticket sync`, exit 2.
#[test]
fn json_mutation_under_drift_is_ok_true_with_warnings_and_exit_2() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Json drift");
    let file = owned_dir(&project, &id).join("ticket.md");
    std::fs::write(&file, b"hand edited").expect("hand edit");

    let output = ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "task", &id, "move", "doing"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let envelope: serde_json::Value = serde_json::from_slice(&output).expect("valid envelope");
    assert_eq!(
        envelope["ok"],
        serde_json::Value::Bool(true),
        "op succeeded"
    );
    let data = &envelope["data"];
    assert_eq!(data["ticket"]["status"], "doing", "committed payload");
    let warnings = data["warnings"].as_array().expect("warnings array");
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0],
        serde_json::json!(
            "mirror drift: docs/tasks/TCK-0001-Json_Drift/ticket.md was modified outside \
             ticket (or deleted); not overwritten. Resolve with `ticket sync`."
        )
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"hand edited");
}

// --- deleted file / deleted dir / repair ------------------------------------------

#[test]
fn deleted_mirror_file_is_drifted_in_audit_and_guard() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "File deleted");
    let dir = owned_dir(&project, &id);
    std::fs::remove_file(dir.join("spec.md")).expect("delete spec.md");

    // Audit: the absent file is drifted (spec: "file absent → drifted").
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .stdout(contains(
            "  drifted:  1  docs/tasks/TCK-0001-File_Deleted/spec.md",
        ))
        .stdout(contains("missing:  0 · extra: 0 · clean: 0"));

    // Mutation guard: the deletion is drift for writes too; siblings fine.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .assert()
        .code(2)
        .stderr(contains(warning_line(
            "docs/tasks/TCK-0001-File_Deleted/spec.md",
        )))
        .stdout(contains("doing"));
    assert!(!dir.join("spec.md").exists(), "stays deleted in M1");
    assert!(dir.join("ticket.md").is_file());

    // And --repair does NOT resurrect it (deleted ≠ missing).
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync", "--repair"])
        .assert()
        .code(2);
    assert!(!dir.join("spec.md").exists(), "repair never touches drift");
}

#[test]
fn deleted_directory_is_missing_and_repair_recreates_it_clean() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Dir deleted");
    let dir = owned_dir(&project, &id);
    std::fs::remove_dir_all(&dir).expect("delete dir");

    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .stdout(contains("  missing:  1  docs/tasks/TCK-0001-Dir_Deleted"))
        .stdout(contains("missing:  1 · extra: 0 · clean: 0"));

    // Repair recreates the whole directory and lands CLEAN → exit 0.
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync", "--repair"])
        .assert()
        .code(0)
        .stdout(contains(
            "  repaired: 3 (missing files/directories created)",
        ))
        .stdout(contains("missing:  0 · extra: 0 · clean: 1"));
    for name in ["ticket.md", "spec.md", "questions.md"] {
        assert!(dir.join(name).is_file(), "{name} recreated");
    }
    let md = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(md.contains("status: todo"), "rendered from DB truth: {md}");

    // A second audit stays clean and silent.
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout("sync audit · TCK\n  missing:  0 · extra: 0 · clean: 1\n");
}

/// Repair with drift present: missing directory recreated, drifted file's
/// bytes untouched, exit stays 2.
#[test]
fn repair_fixes_missing_but_leaves_drift_standing() {
    let (registry, project) = sandbox();
    let drifted = new_ticket(&registry, &project, "Drifted stays");
    let missing = new_ticket(&registry, &project, "Missing fixed");
    let hand_edit = b"precious\n";
    let drifted_dir = owned_dir(&project, &drifted);
    std::fs::write(drifted_dir.join("ticket.md"), hand_edit).expect("hand edit");
    let missing_dir = owned_dir(&project, &missing);
    std::fs::remove_dir_all(&missing_dir).expect("dir gone");

    ticket(&registry)
        .current_dir(project.path())
        .args(["sync", "--repair"])
        .assert()
        .code(2)
        .stdout(contains(
            "  drifted:  1  docs/tasks/TCK-0001-Drifted_Stays/ticket.md",
        ))
        .stdout(contains("missing:  0 · extra: 0 · clean: 1"));
    assert!(missing_dir.join("ticket.md").is_file(), "missing recreated");
    assert_eq!(
        std::fs::read(drifted_dir.join("ticket.md")).unwrap(),
        hand_edit,
        "drift untouched by repair"
    );
}

// --- extra directories & user files -------------------------------------------------

#[test]
fn extra_dirs_are_flagged_and_user_files_ignored() {
    let (registry, project) = sandbox();
    new_ticket(&registry, &project, "Live ticket");
    // Fake orphan: an ID-shaped directory with no ticket behind it.
    std::fs::create_dir_all(task_dir(&project).join("TCK-9999-Fake")).expect("fake dir");
    // Purge-orphan simulation: stash a to-be-purged ticket's dir outside
    // the task dir, purge, put it back (the crash/manual class).
    let doomed = new_ticket(&registry, &project, "Purge me");
    let dir = owned_dir(&project, &doomed);
    let stash = project.path().join("stash");
    std::fs::rename(&dir, &stash).expect("stash");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &doomed, "delete", "--purge", "--yes-purge"])
        .assert()
        .code(0);
    std::fs::rename(&stash, &dir).expect("put back");
    // User files: ignored, never touched.
    std::fs::write(task_dir(&project).join("README.md"), b"user notes\n").expect("readme");
    std::fs::create_dir_all(task_dir(&project).join("my-notes")).expect("user dir");

    let output = ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(output).unwrap();
    let expected = "\
sync audit · TCK
  extra:    1  docs/tasks/TCK-0002-Purge_Me
  extra:    2  docs/tasks/TCK-9999-Fake
  missing:  0 · extra: 2 · clean: 1
";
    assert_eq!(text, expected, "byte-exact audit block");
    assert!(task_dir(&project).join("README.md").is_file());
    assert!(task_dir(&project).join("my-notes").is_dir());
    // Repair never removes extras either.
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync", "--repair"])
        .assert()
        .code(2);
    assert!(dir.is_dir(), "orphan untouched");
}

#[test]
fn tombstones_audit_only_with_all() {
    let (registry, project) = sandbox();
    new_ticket(&registry, &project, "Live ticket");
    let dead = new_ticket(&registry, &project, "Dead ticket");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &dead, "delete"])
        .assert()
        .code(0);
    std::fs::remove_dir_all(owned_dir(&project, &dead)).expect("dir gone");

    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout("sync audit · TCK\n  missing:  0 · extra: 0 · clean: 1\n");
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync", "--all"])
        .assert()
        .code(2)
        .stdout(contains("  missing:  1  docs/tasks/TCK-0002-Dead_Ticket"))
        .stdout(contains("missing:  1 · extra: 0 · clean: 1"));
}

// --- JSON audit + stray temp files + conflict flags ---------------------------------

#[test]
fn sync_json_carries_the_audit_payload() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Json audited");
    std::fs::write(owned_dir(&project, &id).join("ticket.md"), b"hand edit").expect("hand edit");

    let output = ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "sync"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let envelope: serde_json::Value = serde_json::from_slice(&output).expect("envelope");
    assert_eq!(envelope["ok"], serde_json::Value::Bool(true), "audit ok");
    let data = &envelope["data"];
    assert_eq!(data["counts"]["drifted"], 1);
    assert_eq!(data["counts"]["clean"], 0);
    let files = data["tickets"][0]["files"].as_array().unwrap().clone();
    assert_eq!(files[0]["state"], "drifted");
    assert_eq!(
        files[0]["path"],
        "docs/tasks/TCK-0001-Json_Audited/ticket.md"
    );
    assert_eq!(files[1]["state"], "clean");
    assert!(data.get("warnings").is_none(), "audit reports, not warns");
}

#[test]
fn stray_temp_files_are_reported_but_never_removed() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Crashed once");
    let dir = owned_dir(&project, &id);
    std::fs::write(dir.join(".tmpXyZ9"), b"half").expect("stray");

    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout(contains(
            "  stray:    docs/tasks/TCK-0001-Crashed_Once/.tmpXyZ9 (temp file from an \
             interrupted run; not removed)",
        ))
        .stdout(contains("missing:  0 · extra: 0 · clean: 1"));
    assert!(dir.join(".tmpXyZ9").is_file(), "M1 never removes it");
}

/// The SPEC §6 conflict flags parse but are M2 (TCK-0018): exit 1 with a
/// not-implemented error naming the ticket (the audit's "1" exit path).
#[test]
fn conflict_resolution_flags_are_tck_0018() {
    let (registry, project) = sandbox();
    new_ticket(&registry, &project, "Conflict later");
    ticket(&registry)
        .current_dir(project.path())
        .args([
            "sync",
            "--keep-file",
            "docs/tasks/TCK-0001-Conflict_Later/ticket.md",
        ])
        .assert()
        .code(1)
        .stderr(contains(
            "not-implemented: conflict resolution lands in TCK-0018",
        ));
    ticket(&registry)
        .current_dir(project.path())
        .args([
            "sync",
            "--keep-db",
            "docs/tasks/TCK-0001-Conflict_Later/ticket.md",
        ])
        .assert()
        .code(1)
        .stderr(contains("TCK-0018"));
}

// --- rename under drift (binary) ----------------------------------------------------

#[test]
fn title_change_under_drift_renames_but_preserves_the_hand_edit() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Old title here");
    let old_dir = owned_dir(&project, &id);
    std::fs::write(old_dir.join("ticket.md"), b"hand edited\n").expect("hand edit");

    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin(r#"{"title":"New title here"}"#)
        .assert()
        .code(2)
        .stderr(contains(warning_line(
            "docs/tasks/TCK-0001-New_Title_Here/ticket.md",
        )))
        .stdout(contains("New title here")); // the update's own output

    let new_dir = task_dir(&project).join("TCK-0001-New_Title_Here");
    assert!(!old_dir.exists(), "rename happened");
    assert_eq!(
        std::fs::read(new_dir.join("ticket.md")).unwrap(),
        b"hand edited\n",
        "the drifted file moved along, un-overwritten"
    );
    assert!(new_dir.join("spec.md").is_file(), "siblings rewritten");
    // The audit still sees the drift at the new path.
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .stdout(contains(
            "  drifted:  1  docs/tasks/TCK-0001-New_Title_Here/ticket.md",
        ));
}
