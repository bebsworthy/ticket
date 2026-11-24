//! TCK-0011/0017/0018 tests through the real binary: the conflict survival
//! probes (an UNPARSABLE hand edit means every mutation commits to the DB,
//! leaves the file bytes untouched, prints the conflict warning on stderr
//! and exits 2 — JSON mode keeps the ok:true envelope with a `warnings`
//! array; importable hand edits are covered in `import_cli.rs`), the sync
//! report bytes and exit codes (0 imports/adoptions/resolutions only / 2
//! conflicts, missing or extra / 1 operational error, e.g. an unknown
//! conflict path), `--repair` behavior, extra-directory detection, and
//! rename-under-conflict. The resolution matrix is `resolve_cli.rs`.

use crate::common;
use common::owned_dir_in;

use assert_cmd::Command;
use predicates::str::contains;
use rusqlite::Connection;
use tempfile::TempDir;

use common::ids;
use common::World;

thread_local! {
    /// TCK-0128: this test's placeholder map (each test runs on its own
    /// thread): `cli_new_ticket` learns every id it creates in order, so the
    /// `TCK-0001`-style expectations below stay readable.
    static IDS: ids::Ids = ids::Ids::new();
}

/// Rewrite the placeholders in an expectation to this test's real ids.
fn r(text: &str) -> String {
    IDS.with(|ids| ids.real(text))
}

fn ticket(world: &World) -> Command {
    world.cli(world.root()).cmd()
}

/// Fresh world + initialized project inside it.
fn cli_sandbox() -> (World, TempDir) {
    let world = World::new();
    let project = tempfile::tempdir_in(world.root()).unwrap();
    ticket(&world)
        .current_dir(project.path())
        .args(["init", "TCK"])
        .assert()
        .code(0);
    (world, project)
}

fn cli_new_ticket(world: &World, project: &TempDir, title: &str) -> String {
    let out = ticket(world)
        .current_dir(project.path())
        .args(["task", "new", title, "--status", "todo"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let id = String::from_utf8(out)
        .expect("utf8")
        .lines()
        .next()
        .expect("id line")
        .to_string();
    IDS.with(|ids| ids.learn(&id));
    id
}

fn task_dir(project: &TempDir) -> std::path::PathBuf {
    project.path().join("docs/tasks")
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

/// The conflict warning for a file + reason, with the `warning: ` prefix
/// the markdown emitter adds.
fn warning_line(rel_path: &str, reason: &str) -> String {
    format!(
        "warning: mirror conflict: {rel_path} · {reason} · file preserved, not imported — \
         resolve with ticket sync --keep-file or --keep-db"
    )
}

/// The reason an unparsable hand edit carries (the strict frontmatter
/// scan's message).
const NO_FRONTMATTER: &str = "ticket.md frontmatter must start with a '---' line (strict scan)";

// --- hand-edit survival probes ---------------------------------------------------

/// Probe one mutating command against a hand-edited ticket.md: the DB row
/// must change, the file bytes must not, the exact warning must hit
/// stderr, stdout must still carry the command's output, exit code 2.
#[allow(clippy::too_many_arguments)] // a probe table row, not an API
fn assert_drift_survival(
    world: &World,
    project: &TempDir,
    id: &str,
    args: &[&str],
    stdin: Option<&str>,
    db_column: &str,
    db_before: &str,
    db_after: &str,
) {
    // The hand edit is missing title/status — parse fails, so the import
    // refuses and the file survives every mutation as a conflict (the
    // serde_yaml location suffix names the frontmatter start).
    let reason = "ticket.md frontmatter is not valid YAML: missing field `title` at line 2 \
                  column 1";
    let rel = format!("docs/tasks/{id}-Hand_Edited/ticket.md");
    let file = owned_dir_in(&task_dir(project), id).join("ticket.md");
    let hand_edit = b"---\nid: hand\n---\n\nHAND EDIT, DO NOT TOUCH\n";
    std::fs::write(&file, hand_edit).expect("hand edit");
    assert_eq!(ticket_column(project, id, db_column), db_before);

    let mut cmd = ticket(world);
    cmd.current_dir(project.path())
        .args(["task", id])
        .args(args);
    if let Some(payload) = stdin {
        cmd.write_stdin(payload);
    }
    cmd.assert()
        .code(2)
        .stderr(contains(warning_line(&rel, reason)))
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
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Hand edited");

    // update (metadata)
    assert_drift_survival(
        &world,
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
        &world,
        &project,
        &id,
        &["move", "doing"],
        None,
        "status",
        "todo",
        "doing",
    );
    // desc set (content)
    let file = owned_dir_in(&task_dir(&project), &id).join("ticket.md");
    let mut cmd = ticket(&world);
    cmd.current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin("Fresh description.\n")
        .assert()
        .code(2)
        .stderr(contains(warning_line(
            &format!("docs/tasks/{id}-Hand_Edited/ticket.md"),
            "ticket.md frontmatter is not valid YAML: missing field `title` at line 2 \
             column 1",
        )));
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
    let other = cli_new_ticket(&world, &project, "Link partner");
    let mut cmd = ticket(&world);
    cmd.current_dir(project.path())
        .args(["task", &id, "link", "add", "related", &other])
        .assert()
        .code(2)
        .stderr(contains(warning_line(
            &format!("docs/tasks/{id}-Hand_Edited/ticket.md"),
            "ticket.md frontmatter is not valid YAML: missing field `title` at line 2 \
             column 1",
        )))
        .stdout(contains("link added"));
    let related: i64 = db(&project)
        .query_row("SELECT COUNT(*) FROM related", [], |row| row.get(0))
        .unwrap();
    assert_eq!(related, 1, "edge committed");
    // The clean endpoint's file was regenerated with the new link.
    let partner_md =
        std::fs::read_to_string(owned_dir_in(&task_dir(&project), &other).join("ticket.md"))
            .unwrap();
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
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Json drift");
    let file = owned_dir_in(&task_dir(&project), &id).join("ticket.md");
    std::fs::write(&file, b"hand edited").expect("hand edit");

    let output = ticket(&world)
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
        serde_json::json!(r(&format!(
            "mirror conflict: docs/tasks/TCK-0001-Json_Drift/ticket.md · {NO_FRONTMATTER} · \
             file preserved, not imported — resolve with ticket sync --keep-file or --keep-db"
        )))
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"hand edited");
}

// --- deleted file / deleted dir / repair ------------------------------------------

#[test]
fn deleted_mirror_file_is_drifted_in_audit_and_guard() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "File deleted");
    let dir = owned_dir_in(&task_dir(&project), &id);
    std::fs::remove_file(dir.join("spec.md")).expect("delete spec.md");

    // Audit: the absent file is a conflict (spec: "file absent → drifted";
    // deleted-with-recorded-hash is the named TCK-0018 case).
    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .stdout(contains(r(
            "  conflict: 1  docs/tasks/TCK-0001-File_Deleted/spec.md · deleted while its \
             generated hash is recorded",
        )))
        .stdout(contains("conflicts: 1 · missing: 0 · extra: 0 · clean: 0"));

    // Mutation guard: the deletion conflicts for writes too; siblings fine.
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .assert()
        .code(2)
        .stderr(contains(warning_line(
            &r("docs/tasks/TCK-0001-File_Deleted/spec.md"),
            "deleted while its generated hash is recorded — never resurrected; --keep-db \
             regenerates it",
        )))
        .stdout(contains("doing"));
    assert!(!dir.join("spec.md").exists(), "stays deleted");
    assert!(dir.join("ticket.md").is_file());

    // And --repair does NOT resurrect it (deleted ≠ missing).
    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--repair"])
        .assert()
        .code(2);
    assert!(
        !dir.join("spec.md").exists(),
        "repair never touches conflicts"
    );
}

#[test]
fn deleted_directory_is_missing_and_repair_recreates_it_clean() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Dir deleted");
    let dir = owned_dir_in(&task_dir(&project), &id);
    std::fs::remove_dir_all(&dir).expect("delete dir");

    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .stdout(contains(r(
            "  missing:  1  docs/tasks/TCK-0001-Dir_Deleted",
        )))
        .stdout(contains("conflicts: 0 · missing: 1 · extra: 0 · clean: 0"));

    // Repair recreates the whole directory and lands CLEAN → exit 0.
    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--repair"])
        .assert()
        .code(0)
        .stdout(contains(
            "  repaired: 4 (missing files/directories created)",
        ))
        .stdout(contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 1"));
    for name in ["ticket.md", "spec.md", "questions.md"] {
        assert!(dir.join(name).is_file(), "{name} recreated");
    }
    let md = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(md.contains("status: todo"), "rendered from DB truth: {md}");

    // A second audit stays clean and silent.
    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout("sync audit · TCK\n  conflicts: 0 · missing: 0 · extra: 0 · clean: 1\n");
}

/// Repair with drift present: missing directory recreated, drifted file's
/// bytes untouched, exit stays 2.
#[test]
fn repair_fixes_missing_but_leaves_drift_standing() {
    let (world, project) = cli_sandbox();
    let drifted = cli_new_ticket(&world, &project, "Drifted stays");
    let missing = cli_new_ticket(&world, &project, "Missing fixed");
    let hand_edit = b"precious\n";
    let drifted_dir = owned_dir_in(&task_dir(&project), &drifted);
    std::fs::write(drifted_dir.join("ticket.md"), hand_edit).expect("hand edit");
    let missing_dir = owned_dir_in(&task_dir(&project), &missing);
    std::fs::remove_dir_all(&missing_dir).expect("dir gone");

    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--repair"])
        .assert()
        .code(2)
        .stdout(contains(r(&format!(
            "  conflict: 1  docs/tasks/TCK-0001-Drifted_Stays/ticket.md · {NO_FRONTMATTER}"
        ))))
        .stdout(contains("conflicts: 1 · missing: 0 · extra: 0 · clean: 1"));
    assert!(missing_dir.join("ticket.md").is_file(), "missing recreated");
    assert_eq!(
        std::fs::read(drifted_dir.join("ticket.md")).unwrap(),
        hand_edit,
        "conflict untouched by repair"
    );
}

// --- extra directories & user files -------------------------------------------------

#[test]
fn extra_dirs_are_flagged_and_user_files_ignored() {
    let (world, project) = cli_sandbox();
    cli_new_ticket(&world, &project, "Live ticket");
    // Purge-orphan simulation: stash a to-be-purged ticket's dir outside
    // the task dir, purge, put it back (the crash/manual class).
    let doomed = cli_new_ticket(&world, &project, "Purge me");
    let dir = owned_dir_in(&task_dir(&project), &doomed);
    let stash = project.path().join("stash");
    std::fs::rename(&dir, &stash).expect("stash");
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &doomed, "delete", "--purge", "--yes-purge"])
        .assert()
        .code(0);
    std::fs::rename(&stash, &dir).expect("put back");
    // Fake orphan: an ID-shaped (legacy-shaped, TCK-0128) directory with
    // no ticket behind it.
    std::fs::create_dir_all(task_dir(&project).join("TCK-9999-Fake")).expect("fake dir");
    // User files: ignored, never touched.
    std::fs::write(task_dir(&project).join("README.md"), b"user notes\n").expect("readme");
    std::fs::create_dir_all(task_dir(&project).join("my-notes")).expect("user dir");

    let output = ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(output).unwrap();
    // TCK-0132 evolution: the purge-orphan's id is in `_purged.log` — the
    // directory is never adopted back silently (a conflict naming both
    // resolutions, and still extra); the ticket.md-less fake stays extra.
    let stamp = text
        .split("purged on ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .unwrap_or_default()
        .to_string();
    let mut extras = [
        r("docs/tasks/TCK-0002-Purge_Me"),
        "docs/tasks/TCK-9999-Fake".to_string(),
    ];
    extras.sort();
    let expected = r(&format!(
        "\
sync audit · TCK
  conflict: 1  docs/tasks/TCK-0002-Purge_Me/ticket.md · purged on {stamp} by another clone — --keep-db purges it here too, --keep-file restores it
      resolve: ticket sync --keep-file docs/tasks/TCK-0002-Purge_Me/ticket.md
            or ticket sync --keep-db  TCK-0002:ticket.md
  extra:    1  {}
  extra:    2  {}
  conflicts: 1 · missing: 0 · extra: 2 · clean: 1
",
        extras[0], extras[1]
    ));
    assert_eq!(text, expected, "byte-exact sync block");
    assert!(task_dir(&project).join("README.md").is_file());
    assert!(task_dir(&project).join("my-notes").is_dir());
    // Repair never removes extras either.
    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--repair"])
        .assert()
        .code(2);
    assert!(dir.is_dir(), "orphan untouched");
}

/// TCK-8n07: a hand rename of an asset file, byte-exact: one line, exit 0,
/// the `--json` note.
#[test]
fn a_renamed_asset_file_is_one_line_and_one_note() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Renamed asset");
    let run = |args: &[&str]| {
        let out = ticket(&world)
            .current_dir(project.path())
            .args(args)
            .assert()
            .code(0)
            .get_output()
            .stdout
            .clone();
        String::from_utf8(out).unwrap()
    };
    std::fs::write(project.path().join("a.png"), b"bytes").unwrap();
    let added = run(&["task", &id, "asset", "add", "a.png", "--json"]);
    let added: serde_json::Value = serde_json::from_str(&added).unwrap();
    let aid = added["data"]["asset"]["id"].clone();
    let rel = format!("docs/tasks/{id}-Renamed_Asset/assets");
    let mv = |from: &str, to: &str| {
        let dir = project.path().join(&rel);
        std::fs::rename(dir.join(from), dir.join(to)).unwrap();
    };
    mv("a.png", "b.png");
    assert_eq!(
        run(&["sync"]),
        format!(
            "sync audit · TCK\n  renamed:  1  {rel}/a.png → b.png\n  conflicts: 0 · missing: 0 · \
             extra: 0 · clean: 1\n"
        )
    );
    mv("b.png", "c.png");
    let synced: serde_json::Value = serde_json::from_str(&run(&["sync", "--json"])).unwrap();
    assert_eq!(
        synced["data"]["imports"],
        serde_json::json!([{
            "path": format!("{rel}/b.png"),
            "fields": ["renamed"],
            "renamed": {"from": "b.png", "to": "c.png", "asset": aid},
        }])
    );
}

#[test]
fn tombstones_audit_only_with_all() {
    let (world, project) = cli_sandbox();
    cli_new_ticket(&world, &project, "Live ticket");
    let dead = cli_new_ticket(&world, &project, "Dead ticket");
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &dead, "delete"])
        .assert()
        .code(0);
    std::fs::remove_dir_all(owned_dir_in(&task_dir(&project), &dead)).expect("dir gone");

    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout("sync audit · TCK\n  conflicts: 0 · missing: 0 · extra: 0 · clean: 1\n");
    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--all"])
        .assert()
        .code(2)
        .stdout(contains(r(
            "  missing:  1  docs/tasks/TCK-0002-Dead_Ticket",
        )))
        .stdout(contains("conflicts: 0 · missing: 1 · extra: 0 · clean: 1"));
}

// --- JSON audit + stray temp files + conflict flags ---------------------------------

#[test]
fn sync_json_carries_the_audit_payload() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Json audited");
    std::fs::write(
        owned_dir_in(&task_dir(&project), &id).join("ticket.md"),
        b"hand edit",
    )
    .expect("hand edit");

    let output = ticket(&world)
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
    assert_eq!(data["counts"]["conflicts"], 1);
    assert_eq!(data["counts"]["clean"], 0);
    assert_eq!(data["tickets"][0]["state"], "conflict");
    let files = data["tickets"][0]["files"].as_array().unwrap().clone();
    assert_eq!(files[0]["state"], "drifted");
    assert_eq!(
        files[0]["path"],
        r("docs/tasks/TCK-0001-Json_Audited/ticket.md").as_str()
    );
    assert_eq!(files[1]["state"], "clean");
    // The TCK-0017 arrays: the unparsable hand edit is a conflict record
    // with the precise reason; no imports or adoptions happened.
    assert_eq!(data["imports"].as_array().unwrap().len(), 0);
    assert_eq!(data["adoptions"].as_array().unwrap().len(), 0);
    let conflicts = data["conflicts"].as_array().unwrap().clone();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(
        conflicts[0]["path"],
        r("docs/tasks/TCK-0001-Json_Audited/ticket.md").as_str()
    );
    assert_eq!(conflicts[0]["file_hash"].as_str().unwrap().len(), 64);
    assert_eq!(conflicts[0]["db_rev"].as_str().unwrap().len(), 16);
    assert!(conflicts[0]["reason"]
        .as_str()
        .unwrap()
        .contains("must start with a '---' line"));
    assert!(data.get("warnings").is_none(), "audit reports, not warns");
}

#[test]
fn stray_temp_files_are_reported_but_never_removed() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Crashed once");
    let dir = owned_dir_in(&task_dir(&project), &id);
    std::fs::write(dir.join(".tmpXyZ9"), b"half").expect("stray");

    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout(contains(r(
            "  stray:    docs/tasks/TCK-0001-Crashed_Once/.tmpXyZ9 (temp file from an \
             interrupted run; not removed)",
        )))
        .stdout(contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 1"));
    assert!(dir.join(".tmpXyZ9").is_file(), "M1 never removes it");
}

/// The SPEC §6 conflict flags are live (TCK-0018): a path that names no
/// CURRENT conflict is an operational error (exit 1) listing the
/// candidates. The full resolution matrix lives in `resolve_cli.rs`.
#[test]
fn conflict_flag_with_unknown_path_errors_listing_candidates() {
    let (world, project) = cli_sandbox();
    cli_new_ticket(&world, &project, "Conflict later");
    ticket(&world)
        .current_dir(project.path())
        .args([
            "sync",
            "--keep-file",
            &r("docs/tasks/TCK-0001-Conflict_Later/ticket.md"),
        ])
        .assert()
        .code(1)
        .stderr(contains(r(
            "no current conflict matches 'docs/tasks/TCK-0001-Conflict_Later/ticket.md' — \
             candidates: none — the project has no unresolved conflicts",
        )));
}

// --- rename under drift (binary) ----------------------------------------------------

#[test]
fn title_change_under_drift_renames_but_preserves_the_hand_edit() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Old title here");
    let old_dir = owned_dir_in(&task_dir(&project), &id);
    std::fs::write(old_dir.join("ticket.md"), b"hand edited\n").expect("hand edit");

    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin(r#"{"title":"New title here"}"#)
        .assert()
        .code(2)
        .stderr(contains(warning_line(
            &r("docs/tasks/TCK-0001-New_Title_Here/ticket.md"),
            NO_FRONTMATTER,
        )))
        .stdout(contains("New title here")); // the update's own output

    let new_dir = task_dir(&project).join(r("TCK-0001-New_Title_Here"));
    assert!(!old_dir.exists(), "rename happened");
    assert_eq!(
        std::fs::read(new_dir.join("ticket.md")).unwrap(),
        b"hand edited\n",
        "the conflicted file moved along, un-overwritten"
    );
    assert!(new_dir.join("spec.md").is_file(), "siblings rewritten");
    // The audit still sees the conflict at the new path.
    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .stdout(contains(r(&format!(
            "  conflict: 1  docs/tasks/TCK-0001-New_Title_Here/ticket.md · {NO_FRONTMATTER}"
        ))));
}
