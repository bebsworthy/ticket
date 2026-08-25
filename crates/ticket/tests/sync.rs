//! TCK-0011 lib-level tests: the pre-write drift guard inside
//! `mirror::regenerate_ticket` (hand-edited and externally-deleted files
//! survive every regeneration, clean files rewrite, the report names both
//! sides), the spec-exact warning text, the warn-only `ticket sync` audit
//! classification (clean / drifted / missing / extra; user files ignored;
//! `--all` tombstones; stray temp files informational), and `--repair`
//! (creates missing only, never touches drifted). Binary-level probes
//! (exit codes, stderr, JSON envelope) live in `sync_cli.rs`.

use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

use ticket::mirror::{
    classify_mirror_file, drift_warning, locate_ticket, regenerate_ticket, FileAudit,
};
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{ContentTarget, LinkKind};
use ticket::sync::{sync_with, ticket_dir_id};
use ticket::task::{
    content_with, delete_with, link_with, move_with, new_with, update_with, ContentOp, LinkAction,
};

/// A tempdir-backed project (registry + home), resolved fresh per call —
/// the mirror.rs harness shape.
struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

fn sandbox() -> Sandbox {
    let home = tempdir().expect("home tempdir");
    let registry_dir = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let registry_path = registry_dir.path().join("projects.toml");
    let project_path = project.path().to_path_buf();
    let mut registry = Registry::at(&registry_path).expect("registry create");
    init_with(
        "TCK",
        Some(project_path.to_str().expect("utf8 path")),
        None,
        false,
        home.path(),
        &std::env::temp_dir(),
        &mut registry,
    )
    .expect("init");
    Sandbox {
        _home: home,
        _registry_dir: registry_dir,
        _project: project,
        registry_path,
        project_path,
    }
}

impl Sandbox {
    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).expect("registry load");
        resolve_with(None, &self.project_path, &registry).expect("resolve")
    }
}

fn new_ticket(resolved: &mut ResolvedProject, title: &str) -> String {
    let out = new_with(resolved, title, TicketStatus::Todo, None, None).expect("task new");
    out.data["id"].as_str().expect("id").to_string()
}

/// The single `<id>-*` directory under the task dir.
fn owned_dir(resolved: &ResolvedProject, id: &str) -> PathBuf {
    let prefix = format!("{id}-");
    let mut names: Vec<String> = std::fs::read_dir(&resolved.task_dir)
        .expect("read task dir")
        .flatten()
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with(&prefix) && entry.path().is_dir()
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 1, "one dir for {id}: {names:?}");
    resolved.task_dir.join(&names[0])
}

/// The markdown report body of a `sync_with` run, without running repair.
fn audit_markdown(resolved: &ResolvedProject, all: bool) -> ticket::envelope::Output {
    sync_with(resolved, all, false, false).expect("audit")
}

// --- drift warning text ------------------------------------------------------------

#[test]
fn drift_warning_text_is_spec_exact() {
    assert_eq!(
        drift_warning("docs/tasks/TCK-0042-Foo/ticket.md"),
        "mirror drift: docs/tasks/TCK-0042-Foo/ticket.md was modified outside ticket \
         (or deleted); not overwritten. Resolve with `ticket sync`.",
        "one line, exact wording, backticked suggestion"
    );
}

// --- pre-write guard ----------------------------------------------------------------

/// A hand-edited file survives regeneration: bytes untouched, the report
/// names it as drifted, the clean siblings rewrite, and the drift
/// persists on the NEXT pass (the recorded hash never matches the
/// hand-edited bytes until a human resolves).
#[test]
fn hand_edited_file_survives_regeneration_and_drift_persists() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Guarded ticket");
    let dir = owned_dir(&resolved, &id);

    let hand_edit = b"---\nid: TCK-0001\ntitle: HAND EDITED BY A HUMAN\n---\n\ntouched\n";
    std::fs::write(dir.join("ticket.md"), hand_edit).expect("hand edit");

    let report = regenerate_ticket(&resolved, &id).expect("regen under drift");
    let rel = "docs/tasks/TCK-0001-Guarded_Ticket/ticket.md";
    assert_eq!(report.drifted, vec![rel.to_string()], "drifted: {report:?}");
    assert_eq!(report.written.len(), 2, "siblings rewrite: {report:?}");
    assert!(!report.written.contains(&rel.to_string()));
    assert!(!report.is_clean());

    // The bytes on disk are STILL the hand edit — never overwritten.
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        hand_edit,
        "M1 never destroys hand edits"
    );
    // The siblings were rewritten (our content; the guard allows them).
    assert!(std::fs::read(dir.join("spec.md")).unwrap().is_empty());
    assert!(dir.join("questions.md").is_file());

    // Drift persists on the next pass — while the DB write still commits.
    update_with(&mut resolved, &id, br#"{"status":"doing"}"#.as_ref()).expect("update commits");
    let status = resolved
        .store
        .get_ticket(&id)
        .unwrap()
        .unwrap()
        .status
        .clone();
    assert_eq!(status, "doing", "DB is the truth and is never rolled back");
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        hand_edit,
        "second pass also refuses"
    );
}

/// An externally deleted file is drift (spec: "file absent → drifted"),
/// not a recreated file: the guard refuses to rewrite it.
#[test]
fn externally_deleted_file_is_drift_not_recreated() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Half deleted");
    let dir = owned_dir(&resolved, &id);
    std::fs::remove_file(dir.join("spec.md")).expect("hand delete");

    let report = regenerate_ticket(&resolved, &id).expect("regen");
    assert_eq!(
        report.drifted,
        vec!["docs/tasks/TCK-0001-Half_Deleted/spec.md".to_string()],
        "{report:?}"
    );
    assert!(!dir.join("spec.md").exists(), "deleted file stays deleted");
}

/// Crash-artifact continuity (TCK-0010's invariant, now through the
/// guard): a file whose bytes still match the recorded hash is CLEAN —
/// the next write goes through and self-heals, no drift.
#[test]
fn unchanged_file_with_recorded_hash_is_not_drift_and_self_heals() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Crash window");
    let dir = owned_dir(&resolved, &id);
    let before = std::fs::read(dir.join("ticket.md")).unwrap();

    // The post-crash state the poison-hook class produces: file bytes
    // intact (they still match the recorded row) while the DB moved on.
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let report = regenerate_ticket(&resolved, &id).expect("regen");
    assert!(
        report.is_clean(),
        "bytes match the row → no drift: {report:?}"
    );
    let after = std::fs::read(dir.join("ticket.md")).unwrap();
    assert_ne!(before, after, "the stale file was rewritten (self-heal)");
    assert!(String::from_utf8(after).unwrap().contains("status: doing"));
}

/// Journal decision, pinned: a title change (directory rename) under
/// drift renames the directory but keeps the drifted file's bytes; the
/// file stays drifted (present, never generated at the new path).
#[test]
fn rename_under_drift_proceeds_and_keeps_the_hand_edit() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Old title here");
    let old_dir = owned_dir(&resolved, &id);
    let hand_edit = b"hand edited bytes\n";
    std::fs::write(old_dir.join("ticket.md"), hand_edit).expect("hand edit");

    update_with(
        &mut resolved,
        &id,
        br#"{"title":"New title here"}"#.as_ref(),
    )
    .expect("update");
    let new_dir = owned_dir(&resolved, &id);
    assert!(
        new_dir.ends_with("TCK-0001-New_Title_Here"),
        "rename happened"
    );
    assert!(!old_dir.exists(), "old directory consumed by the rename");
    assert_eq!(
        std::fs::read(new_dir.join("ticket.md")).unwrap(),
        hand_edit,
        "the drifted file moved along, un-overwritten"
    );
    // The drift is still detectable after the rename.
    let mirror = locate_ticket(&resolved, &id).expect("locate");
    assert_eq!(
        classify_mirror_file(&resolved, &mirror, "ticket.md").unwrap(),
        FileAudit::Drifted,
        "drift survives the rename"
    );
    // The siblings were rewritten in the new directory.
    assert!(new_dir.join("spec.md").is_file());
    assert!(new_dir.join("questions.md").is_file());
}

/// A mutation reaching BOTH endpoints (link add) reports drift from
/// either side and never overwrites either hand edit; the edge commits.
#[test]
fn link_add_reports_drift_from_both_endpoints() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let a = new_ticket(&mut resolved, "Endpoint A");
    let b = new_ticket(&mut resolved, "Endpoint B");
    let edit_a = b"endpoint A hand edit\n";
    let edit_b = b"endpoint B hand edit\n";
    std::fs::write(owned_dir(&resolved, &a).join("ticket.md"), edit_a).expect("edit A");
    std::fs::write(owned_dir(&resolved, &b).join("ticket.md"), edit_b).expect("edit B");

    let out = link_with(&mut resolved, &a, LinkAction::Add, LinkKind::Related, &b)
        .expect("link add commits");
    assert_eq!(out.warnings.len(), 2, "one warning per drifted file");
    assert!(out
        .warnings
        .contains(&drift_warning("docs/tasks/TCK-0001-Endpoint_A/ticket.md")));
    assert!(out
        .warnings
        .contains(&drift_warning("docs/tasks/TCK-0002-Endpoint_B/ticket.md")));
    // The edge committed anyway.
    let links = resolved.store.ticket_links(&a).unwrap();
    assert!(links.related.contains(&b));
    assert_eq!(
        std::fs::read(owned_dir(&resolved, &a).join("ticket.md")).unwrap(),
        edit_a
    );
    assert_eq!(
        std::fs::read(owned_dir(&resolved, &b).join("ticket.md")).unwrap(),
        edit_b
    );
}

// --- audit classification --------------------------------------------------------

#[test]
fn audit_classifies_all_four_states_and_ignores_user_files() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let clean1 = new_ticket(&mut resolved, "Clean one");
    let clean2 = new_ticket(&mut resolved, "Clean two");
    let drifted = new_ticket(&mut resolved, "Drifted one");
    let deleted_file = new_ticket(&mut resolved, "Deleted file");
    let missing = new_ticket(&mut resolved, "Missing dir");

    // drifted: hand-edit ticket.md
    std::fs::write(owned_dir(&resolved, &drifted).join("ticket.md"), b"hand\n").expect("edit");
    // drifted (deleted-file flavor): remove spec.md
    std::fs::remove_file(owned_dir(&resolved, &deleted_file).join("spec.md")).expect("rm");
    // missing: remove the whole directory
    std::fs::remove_dir_all(owned_dir(&resolved, &missing)).expect("rmdir");
    // extra: a directory whose id matches no ticket + user files
    std::fs::create_dir_all(resolved.task_dir.join("TCK-9999-Fake_Orphan")).expect("mkdir");
    std::fs::write(resolved.task_dir.join("README.md"), b"user file\n").expect("readme");
    std::fs::create_dir_all(resolved.task_dir.join("random-notes")).expect("user dir");

    let out = audit_markdown(&resolved, false);
    // Spec-exact markdown block for this fixture.
    let expected = "\
sync audit · TCK
  drifted:  1  docs/tasks/TCK-0003-Drifted_One/ticket.md
  drifted:  2  docs/tasks/TCK-0004-Deleted_File/spec.md
  missing:  1  docs/tasks/TCK-0005-Missing_Dir
  extra:    1  docs/tasks/TCK-9999-Fake_Orphan
  missing:  1 · extra: 1 · clean: 2";
    assert_eq!(out.markdown, expected, "audit markdown is spec-exact");
    assert!(
        out.needs_attention_code(),
        "exit 2 while drift/missing/extra remain"
    );
    assert!(
        out.warnings.is_empty(),
        "the audit reports, it does not warn"
    );

    // JSON shape: counts + per-ticket states + extra list.
    let data = &out.data;
    assert_eq!(
        data["counts"],
        serde_json::json!({"drifted": 2, "missing": 1, "extra": 1, "clean": 2})
    );
    assert_eq!(
        data["extra"],
        serde_json::json!(["docs/tasks/TCK-9999-Fake_Orphan"])
    );
    let by_id = |id: &str| {
        data["tickets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .unwrap_or_else(|| panic!("ticket {id} missing from audit JSON"))
            .clone()
    };
    assert_eq!(by_id(&clean1)["state"], "clean");
    assert_eq!(by_id(&clean2)["state"], "clean");
    assert_eq!(by_id(&drifted)["state"], "drifted");
    assert_eq!(by_id(&deleted_file)["state"], "drifted");
    assert_eq!(by_id(&missing)["state"], "missing");
    let files = by_id(&drifted)["files"].as_array().unwrap().clone();
    assert_eq!(files.len(), 3);
    assert_eq!(
        files[0]["path"],
        "docs/tasks/TCK-0003-Drifted_One/ticket.md"
    );
    assert_eq!(files[0]["state"], "drifted"); // ticket.md
    assert_eq!(files[1]["state"], "clean"); // spec.md
    assert_eq!(files[2]["state"], "clean"); // questions.md
                                            // The missing ticket's files all report missing.
    for file in by_id(&missing)["files"].as_array().unwrap() {
        assert_eq!(file["state"], "missing");
    }
    // User files and non-matching dirs appear nowhere.
    assert!(!out.markdown.contains("README.md"));
    assert!(!out.markdown.contains("random-notes"));
}

/// A clean project audits clean (exit-0 path) with the zero-counts line.
#[test]
fn clean_project_audits_clean() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    new_ticket(&mut resolved, "Only ticket");
    let out = audit_markdown(&resolved, false);
    assert_eq!(
        out.markdown,
        "sync audit · TCK\n  missing:  0 · extra: 0 · clean: 1"
    );
    assert!(!out.needs_attention_code(), "exit 0 when clean");
}

/// `--all` pulls tombstoned tickets into the audit; without it they are
/// invisible (and their retained directories are never "extra").
#[test]
fn all_includes_tombstoned_tickets() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    new_ticket(&mut resolved, "Live ticket");
    let dead = new_ticket(&mut resolved, "Dead ticket");
    delete_with(&mut resolved, &dead, false, false, false, &mut || {
        Ok(String::new())
    })
    .expect("soft delete");
    let dead_dir = owned_dir(&resolved, &dead);

    let out = audit_markdown(&resolved, false);
    assert_eq!(out.data["counts"]["clean"], 1, "only the live ticket");
    assert_eq!(out.data["counts"]["missing"], 0);
    assert_eq!(
        out.data["extra"],
        serde_json::json!([]),
        "tombstone dir is not extra"
    );

    let out = audit_markdown(&resolved, true);
    assert_eq!(
        out.data["counts"]["clean"], 2,
        "live + tombstone, both clean"
    );

    // Tombstone directory gone: invisible without --all, missing with it.
    std::fs::remove_dir_all(&dead_dir).expect("rmdir");
    let out = audit_markdown(&resolved, false);
    assert_eq!(out.data["counts"]["missing"], 0);
    assert_eq!(out.data["extra"], serde_json::json!([]), "still not extra");
    let out = audit_markdown(&resolved, true);
    assert_eq!(out.data["counts"]["missing"], 1);
    assert!(out
        .markdown
        .contains("  missing:  1  docs/tasks/TCK-0002-Dead_Ticket"));
}

/// Stray `.tmp*` crash artifacts are reported informationally — one line
/// each, no counts impact, no removal, no attention.
#[test]
fn stray_temp_files_are_informational_only() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    new_ticket(&mut resolved, "Crashed once");
    let dir = owned_dir(&resolved, "TCK-0001");
    std::fs::write(dir.join(".tmpAbC123"), b"half").expect("stray temp");

    let out = audit_markdown(&resolved, false);
    assert!(out
        .markdown
        .contains("  stray:    docs/tasks/TCK-0001-Crashed_Once/.tmpAbC123"));
    assert!(out.markdown.contains("missing:  0 · extra: 0 · clean: 1"));
    assert!(dir.join(".tmpAbC123").is_file(), "never removed");
    assert!(
        !out.needs_attention_code(),
        "strays alone are not attention"
    );
}

// --- repair -----------------------------------------------------------------------

/// `--repair` recreates a missing directory wholesale (nothing on disk to
/// destroy) and lands the audit clean → exit 0.
#[test]
fn repair_recreates_a_missing_directory_and_lands_clean() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Lost dir");
    content_with(
        &mut resolved,
        &id,
        ContentTarget::Desc,
        ContentOp::Set,
        b"Description bytes.\n".as_ref(),
        false,
    )
    .expect("desc");
    let dir = owned_dir(&resolved, &id);
    std::fs::remove_dir_all(&dir).expect("hand delete");

    let out = sync_with(&resolved, false, true, false).expect("repair");
    assert!(out
        .markdown
        .contains("  repaired: 3 (missing files/directories created)"));
    assert!(dir.join("ticket.md").is_file(), "directory recreated");
    let text = String::from_utf8(std::fs::read(dir.join("ticket.md")).unwrap()).unwrap();
    assert!(
        text.contains("Description bytes."),
        "rendered from DB truth"
    );
    assert_eq!(
        out.data["repaired"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p.as_str().unwrap().ends_with("ticket.md"))
            .count(),
        1
    );
    // Post-repair state: clean, exit 0.
    assert_eq!(
        out.data["counts"],
        serde_json::json!({"drifted": 0, "missing": 0, "extra": 0, "clean": 1})
    );
    assert!(!out.needs_attention_code(), "repaired to clean exits 0");
}

/// `--repair` never touches drift: the hand-edited file keeps its bytes,
/// the deleted file stays deleted, only the missing directory is created,
/// and the exit stays 2 while drift remains.
#[test]
fn repair_never_touches_drifted_files() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let drifted = new_ticket(&mut resolved, "Drifted stays");
    let missing = new_ticket(&mut resolved, "Missing fixed");
    let hand_edit = b"precious hand edit\n";
    let drifted_dir = owned_dir(&resolved, &drifted);
    std::fs::write(drifted_dir.join("ticket.md"), hand_edit).expect("hand edit");
    std::fs::remove_file(drifted_dir.join("questions.md")).expect("hand delete one file");
    let missing_dir = owned_dir(&resolved, &missing);
    std::fs::remove_dir_all(&missing_dir).expect("dir gone");

    let out = sync_with(&resolved, false, true, false).expect("repair");
    // Missing side: fully recreated.
    assert!(missing_dir.join("ticket.md").is_file());
    // Drifted side: bytes intact, deleted file still gone.
    assert_eq!(
        std::fs::read(drifted_dir.join("ticket.md")).unwrap(),
        hand_edit,
        "repair never overwrites a hand edit"
    );
    assert!(
        !drifted_dir.join("questions.md").exists(),
        "deleted ≠ missing"
    );
    // Still attention: the drifted ticket keeps exit 2.
    assert_eq!(
        out.data["counts"],
        serde_json::json!({"drifted": 1, "missing": 0, "extra": 0, "clean": 1})
    );
    assert!(out.needs_attention_code());
}

// --- extra-dir shape ---------------------------------------------------------------

#[test]
fn extra_dir_shape_matches_the_id_pattern_greedily() {
    assert_eq!(
        ticket_dir_id("TCK-0012-Skill_install"),
        Some("TCK-0012".into())
    );
    assert_eq!(
        ticket_dir_id("TCK-0012-SKILL-INSTALL"),
        Some("TCK-0012".into()),
        "slug dashes do not extend the id"
    );
    assert_eq!(
        ticket_dir_id("AB-CD-0034-X"),
        Some("AB-CD-0034".into()),
        "multi-dash shortcodes take the longest id prefix"
    );
    assert_eq!(ticket_dir_id("README.md"), None);
    assert_eq!(ticket_dir_id("notes"), None);
    assert_eq!(
        ticket_dir_id("tck-0012-lower"),
        None,
        "shortcodes are upper"
    );
    assert_eq!(ticket_dir_id("TCK-001234-X"), None, "exactly 4 digits");
    assert_eq!(ticket_dir_id("TCK-0012"), None, "slug separator required");
    assert_eq!(ticket_dir_id("TCK-0012-"), Some("TCK-0012".into()));
    assert_eq!(ticket_dir_id("TCK-0012-3-X"), Some("TCK-0012".into()));
    assert_eq!(
        ticket_dir_id("A-0001-x"),
        Some("A-0001".into()),
        "the pattern's star may match empty — literal reading"
    );
}

/// A purged ticket's directory coming back (the purge-without-dir-removal
/// simulation: stash outside the task dir, purge, put it back) is extra.
#[test]
fn purged_tickets_directory_renamed_back_is_extra() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let doomed = new_ticket(&mut resolved, "Purge me");
    new_ticket(&mut resolved, "Bystander");
    let dir = owned_dir(&resolved, &doomed);
    // Stash OUTSIDE the task dir (purge removes every <id>-* directory).
    let stash = resolved.root.join("stashed-mirror-dir");
    std::fs::rename(&dir, &stash).expect("stash dir");
    delete_with(&mut resolved, &doomed, true, true, false, &mut || {
        Ok(String::new())
    })
    .expect("purge");
    // The crash/orphan class: the directory returns with no ticket row.
    std::fs::rename(&stash, &dir).expect("put it back");

    let out = audit_markdown(&resolved, false);
    assert_eq!(
        out.data["extra"],
        serde_json::json!(["docs/tasks/TCK-0001-Purge_Me"]),
        "orphan of a purged ticket is extra"
    );
    assert!(out
        .markdown
        .contains("  extra:    1  docs/tasks/TCK-0001-Purge_Me"));
    assert_eq!(out.data["counts"]["clean"], 1);
    assert!(out.needs_attention_code());
}
