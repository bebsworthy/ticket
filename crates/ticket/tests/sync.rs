//! TCK-0011/0017 lib-level tests: the pre-write guard inside
//! `mirror::regenerate_ticket` (an importable hand edit of ticket.md /
//! spec.md is imported when the DB side is clean; an unparsable file, a
//! hand-edited questions.md, and externally-deleted files are conflicts
//! that survive every regeneration; clean files rewrite; the report
//! names imports and conflicts), the conflict warning text, the
//! `ticket sync` engine (imports + adoptions + the
//! clean/conflict/missing/extra audit; user files ignored; `--all`
//! tombstones; stray temp files informational), and `--repair` (creates
//! missing only, never touches conflicts). Binary-level probes (exit
//! codes, stderr, JSON envelope) live in `sync_cli.rs` and
//! `import_cli.rs`.

use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

#[path = "common/ids.rs"]
mod ids;

thread_local! {
    /// TCK-0128: this test's placeholder map (each test runs on its own
    /// thread): `new_ticket` learns every id it creates, in order.
    static IDS: ids::Ids = ids::Ids::new();
}

/// Rewrite the placeholders in an expectation to this test's real ids.
fn r(text: &str) -> String {
    IDS.with(|ids| ids.real(text))
}

use ticket::mirror::{
    classify_mirror_file, conflict_warning, locate_ticket, regenerate_ticket, ConflictRecord,
    FileAudit,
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
    let id = out.data["id"].as_str().expect("id").to_string();
    IDS.with(|ids| ids.learn(&id));
    id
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

// --- conflict warning text ---------------------------------------------------------

#[test]
fn conflict_warning_text_is_one_line_and_names_the_resolution_flags() {
    let record = ConflictRecord {
        path: "docs/tasks/TCK-0042-Foo/ticket.md".to_string(),
        file_hash: "ab".to_string(),
        db_rev: "cd".to_string(),
        reason: "both sides changed since the last generation (database revision cd)".to_string(),
        duplicate: None,
        regressed: None,
    };
    assert_eq!(
        conflict_warning(&record),
        "mirror conflict: docs/tasks/TCK-0042-Foo/ticket.md · both sides changed since the \
         last generation (database revision cd) · file preserved, not imported — resolve with \
         ticket sync --keep-file or --keep-db",
        "one line: path · reason · preserved + the resolution flags"
    );
}

// --- pre-write guard ----------------------------------------------------------------

/// An UNPARSABLE hand edit survives regeneration as a conflict: bytes
/// untouched, the report names the file with the parse error, the clean
/// siblings rewrite, and the conflict persists on the NEXT pass (the
/// recorded hash never matches the hand-edited bytes until a human or
/// TCK-0018 resolves).
#[test]
fn unparsable_hand_edit_survives_regeneration_and_conflict_persists() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Guarded ticket");
    let dir = owned_dir(&resolved, &id);

    let hand_edit = r("---\nid: TCK-0001\ntitle: HAND EDITED BY A HUMAN\n---\n\ntouched\n");
    let hand_edit = hand_edit.as_bytes();
    std::fs::write(dir.join("ticket.md"), hand_edit).expect("hand edit");

    let report = regenerate_ticket(&resolved, &id).expect("regen under drift");
    let rel = r("docs/tasks/TCK-0001-Guarded_Ticket/ticket.md");
    let rel = rel.as_str();
    assert_eq!(report.conflicts.len(), 1, "one conflict: {report:?}");
    assert_eq!(report.conflicts[0].path, rel);
    assert!(
        report.conflicts[0]
            .reason
            .contains("missing field `status`"),
        "the reason carries the YAML error: {}",
        report.conflicts[0].reason
    );
    // spec.md, questions.md and (TCK-0130) the clean history.log.
    assert_eq!(report.written.len(), 3, "siblings rewrite: {report:?}");
    assert!(!report.written.contains(&rel.to_string()));
    assert!(!report.is_clean());

    // The bytes on disk are STILL the hand edit — never overwritten.
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        hand_edit,
        "conflicted files are never destroyed"
    );
    // The siblings were rewritten (our content; the guard allows them).
    assert!(std::fs::read(dir.join("spec.md")).unwrap().is_empty());
    assert!(dir.join("questions.md").is_file());

    // The conflict persists on the next pass — while the DB write commits.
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

/// An externally deleted file is a conflict (spec: "file absent →
/// drifted", deleted-with-recorded-hash — the named TCK-0018 case), not a
/// recreated file: the guard refuses to rewrite it.
#[test]
fn externally_deleted_file_conflicts_and_is_not_recreated() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Half deleted");
    let dir = owned_dir(&resolved, &id);
    std::fs::remove_file(dir.join("spec.md")).expect("hand delete");

    let report = regenerate_ticket(&resolved, &id).expect("regen");
    assert_eq!(report.conflicts.len(), 1, "{report:?}");
    assert_eq!(
        report.conflicts[0].path,
        r("docs/tasks/TCK-0001-Half_Deleted/spec.md")
    );
    assert!(
        report.conflicts[0]
            .reason
            .contains("deleted while its generated hash is recorded"),
        "{}",
        report.conflicts[0].reason
    );
    assert_eq!(report.conflicts[0].file_hash.len(), 64, "the recorded hash");
    assert!(!dir.join("spec.md").exists(), "deleted file stays deleted");
}

/// Crash-artifact continuity (TCK-0010's invariant, now through the
/// guard): a file whose bytes still match the recorded hash is CLEAN —
/// the next write goes through and self-heals, no conflict, no import.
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
        "bytes match the row → no conflict: {report:?}"
    );
    assert!(report.imported.is_empty(), "nothing to import");
    let after = std::fs::read(dir.join("ticket.md")).unwrap();
    assert_ne!(before, after, "the stale file was rewritten (self-heal)");
    assert!(String::from_utf8(after).unwrap().contains("status: doing"));
}

/// Journal decision, pinned: a title change (directory rename) under a
/// conflict renames the directory but keeps the conflicted file's bytes;
/// the file stays drifted (present, never generated at the new path).
#[test]
fn rename_under_conflict_proceeds_and_keeps_the_hand_edit() {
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
        new_dir.ends_with(r("TCK-0001-New_Title_Here")),
        "rename happened"
    );
    assert!(!old_dir.exists(), "old directory consumed by the rename");
    assert_eq!(
        std::fs::read(new_dir.join("ticket.md")).unwrap(),
        hand_edit,
        "the conflicted file moved along, un-overwritten"
    );
    // The conflict is still detectable after the rename.
    let mirror = locate_ticket(&resolved, &id).expect("locate");
    assert_eq!(
        classify_mirror_file(&resolved, &mirror, "ticket.md").unwrap(),
        FileAudit::Drifted,
        "conflict survives the rename"
    );
    // The siblings were rewritten in the new directory.
    assert!(new_dir.join("spec.md").is_file());
    assert!(new_dir.join("questions.md").is_file());
}

/// A mutation reaching BOTH endpoints (link add) reports conflicts from
/// either side and never overwrites either hand edit; the edge commits.
#[test]
fn link_add_reports_conflicts_from_both_endpoints() {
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
    assert_eq!(out.warnings.len(), 2, "one warning per conflicted file");
    assert!(out.warnings.contains(&conflict_warning(&ConflictRecord {
        path: r("docs/tasks/TCK-0001-Endpoint_A/ticket.md"),
        file_hash: String::new(),
        db_rev: String::new(),
        reason: "ticket.md frontmatter must start with a '---' line (strict scan)".to_string(),
        duplicate: None,
        regressed: None,
    })));
    assert!(out.warnings.contains(&conflict_warning(&ConflictRecord {
        path: r("docs/tasks/TCK-0002-Endpoint_B/ticket.md"),
        file_hash: String::new(),
        db_rev: String::new(),
        reason: "ticket.md frontmatter must start with a '---' line (strict scan)".to_string(),
        duplicate: None,
        regressed: None,
    })));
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
    let _ = &clean1;

    // conflict: hand-edit ticket.md (unparsable → not importable)
    std::fs::write(owned_dir(&resolved, &drifted).join("ticket.md"), b"hand\n").expect("edit");
    // conflict (deleted-file flavor): remove spec.md
    std::fs::remove_file(owned_dir(&resolved, &deleted_file).join("spec.md")).expect("rm");
    // missing: remove the whole directory
    std::fs::remove_dir_all(owned_dir(&resolved, &missing)).expect("rmdir");
    // extra: a directory whose id matches no ticket + user files
    std::fs::create_dir_all(resolved.task_dir.join("TCK-9999-Fake_Orphan")).expect("mkdir");
    std::fs::write(resolved.task_dir.join("README.md"), b"user file\n").expect("readme");
    std::fs::create_dir_all(resolved.task_dir.join("random-notes")).expect("user dir");

    let out = audit_markdown(&resolved, false);
    // The report block for this fixture: the two drifted files surface as
    // conflicts with their reasons — each carrying the TCK-0018 resolve
    // commands (the non-TTY listing) — the missing dir and the orphan
    // keep their TCK-0011 lines, and the counts line restates drift as
    // conflicts.
    // TCK-0128: conflicts list in path order — the two ids' hash order.
    let drifted_block = "docs/tasks/TCK-0003-Drifted_One/ticket.md · ticket.md frontmatter must \
start with a '---' line (strict scan)
      resolve: ticket sync --keep-file docs/tasks/TCK-0003-Drifted_One/ticket.md
            or ticket sync --keep-db  TCK-0003:ticket.md";
    let deleted_block = "docs/tasks/TCK-0004-Deleted_File/spec.md · deleted while its generated \
hash is recorded — never resurrected; --keep-db regenerates it
      resolve: ticket sync --keep-file docs/tasks/TCK-0004-Deleted_File/spec.md
            or ticket sync --keep-db  TCK-0004:spec.md";
    let mut blocks = [r(drifted_block), r(deleted_block)];
    blocks.sort();
    let expected = format!(
        "sync audit · TCK\n  conflict: 1  {}\n  conflict: 2  {}\n{}",
        blocks[0],
        blocks[1],
        r("  missing:  1  docs/tasks/TCK-0005-Missing_Dir
  extra:    1  docs/tasks/TCK-9999-Fake_Orphan
  conflicts: 2 · missing: 1 · extra: 1 · clean: 2")
    );
    assert_eq!(out.markdown, expected, "audit markdown is exact");
    assert!(
        out.needs_attention_code(),
        "exit 2 while conflicts/missing/extra remain"
    );
    assert!(
        out.warnings.is_empty(),
        "the audit reports, it does not warn"
    );

    // JSON shape: counts + per-ticket states + extra list + the TCK-0017
    // arrays (imports/adoptions empty here, conflicts carried in full).
    let data = &out.data;
    assert_eq!(
        data["counts"],
        serde_json::json!({"conflicts": 2, "missing": 1, "extra": 1, "clean": 2})
    );
    assert_eq!(
        data["extra"],
        serde_json::json!(["docs/tasks/TCK-9999-Fake_Orphan"])
    );
    assert_eq!(data["imports"], serde_json::json!([]));
    assert_eq!(data["adoptions"], serde_json::json!([]));
    assert_eq!(data["conflicts"].as_array().unwrap().len(), 2);
    let first_path = blocks[0].split(' ').next().unwrap();
    assert_eq!(data["conflicts"][0]["path"], first_path);
    assert_eq!(data["conflicts"][1]["db_rev"].as_str().unwrap().len(), 16);
    let by_id = |id: &str| {
        data["tickets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .unwrap_or_else(|| panic!("ticket {id} missing from audit JSON"))
            .clone()
    };
    assert_eq!(by_id(&clean2)["state"], "clean");
    assert_eq!(by_id(&drifted)["state"], "conflict");
    assert_eq!(by_id(&deleted_file)["state"], "conflict");
    assert_eq!(by_id(&missing)["state"], "missing");
    let files = by_id(&drifted)["files"].as_array().unwrap().clone();
    assert_eq!(files.len(), 4);
    assert_eq!(
        files[0]["path"],
        r("docs/tasks/TCK-0003-Drifted_One/ticket.md").as_str()
    );
    assert_eq!(files[0]["state"], "drifted"); // ticket.md
    assert_eq!(files[1]["state"], "clean"); // spec.md
    assert_eq!(files[2]["state"], "clean"); // questions.md
    assert_eq!(files[3]["state"], "clean"); // history.log (TCK-0130)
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
        "sync audit · TCK\n  conflicts: 0 · missing: 0 · extra: 0 · clean: 1"
    );
    assert!(!out.needs_attention_code(), "exit 0 when clean");
}

/// `--all` pulls tombstoned tickets into the sync; without it they are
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
        .contains(&r("  missing:  1  docs/tasks/TCK-0002-Dead_Ticket")));
}

/// Stray `.tmp*` crash artifacts are reported informationally — one line
/// each, no counts impact, no removal, no attention.
#[test]
fn stray_temp_files_are_informational_only() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    new_ticket(&mut resolved, "Crashed once");
    let dir = owned_dir(&resolved, &r("TCK-0001"));
    std::fs::write(dir.join(".tmpAbC123"), b"half").expect("stray temp");

    let out = audit_markdown(&resolved, false);
    assert!(out.markdown.contains(&r(
        "  stray:    docs/tasks/TCK-0001-Crashed_Once/.tmpAbC123"
    )));
    assert!(out
        .markdown
        .contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 1"));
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
        .contains("  repaired: 4 (missing files/directories created)"));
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
        serde_json::json!({"conflicts": 0, "missing": 0, "extra": 0, "clean": 1})
    );
    assert!(!out.needs_attention_code(), "repaired to clean exits 0");
}

/// `--repair` never touches conflicts: the hand-edited file keeps its
/// bytes, the deleted file stays deleted, only the missing directory is
/// created, and the exit stays 2 while a conflict remains.
#[test]
fn repair_never_touches_conflicted_files() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let drifted = new_ticket(&mut resolved, "Drifted stays");
    let missing = new_ticket(&mut resolved, "Missing fixed");
    let hand_edit = b"precious hand edit\n";
    let drifted_dir = owned_dir(&resolved, &drifted);
    std::fs::write(drifted_dir.join("ticket.md"), hand_edit).expect("hand edit");
    // (spec.md: an absent questions.md is a local view, regenerable —
    // TCK-h33c — never a deleted-file conflict.)
    std::fs::remove_file(drifted_dir.join("spec.md")).expect("hand delete one file");
    let missing_dir = owned_dir(&resolved, &missing);
    std::fs::remove_dir_all(&missing_dir).expect("dir gone");

    let out = sync_with(&resolved, false, true, false).expect("repair");
    // Missing side: fully recreated.
    assert!(missing_dir.join("ticket.md").is_file());
    // Conflicted side: bytes intact, deleted file still gone.
    assert_eq!(
        std::fs::read(drifted_dir.join("ticket.md")).unwrap(),
        hand_edit,
        "repair never overwrites a hand edit"
    );
    assert!(!drifted_dir.join("spec.md").exists(), "deleted ≠ missing");
    // Still attention: the conflicted ticket keeps exit 2.
    assert_eq!(
        out.data["counts"],
        serde_json::json!({"conflicts": 1, "missing": 0, "extra": 0, "clean": 1})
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
    assert_eq!(
        ticket_dir_id("TCK-001234-X"),
        Some("TCK-001234".into()),
        "legacy suffixes are 4+ digits (TCK-0128: ids past 9999 too)"
    );
    assert_eq!(ticket_dir_id("TCK-012-X"), None, "fewer than 4 digits");
    assert_eq!(ticket_dir_id("TCK-0012"), None, "slug separator required");
    assert_eq!(ticket_dir_id("TCK-0012-"), Some("TCK-0012".into()));
    assert_eq!(ticket_dir_id("TCK-0012-3-X"), Some("TCK-0012".into()));
    assert_eq!(
        ticket_dir_id("A-0001-x"),
        Some("A-0001".into()),
        "the pattern's star may match empty — literal reading"
    );
    // TCK-0128: hash ids (lowercase Crockford, ≥4 chars, at least one
    // letter) — the first hash-shaped segment ends the id.
    assert_eq!(ticket_dir_id("TCK-k3v9-Slug"), Some("TCK-k3v9".into()));
    assert_eq!(
        ticket_dir_id("AB-CD-k3v9-X"),
        Some("AB-CD-k3v9".into()),
        "multi-dash shortcodes"
    );
    assert_eq!(
        ticket_dir_id("TCK-k3v9-2fa"),
        Some("TCK-k3v9".into()),
        "a digit-leading slug never extends the id"
    );
    assert_eq!(
        ticket_dir_id("TCK-k3v9x-Long"),
        Some("TCK-k3v9x".into()),
        "suffixes grow past 4"
    );
    assert_eq!(ticket_dir_id("TCK-K3V9-X"), None, "suffixes are lower case");
    assert_eq!(ticket_dir_id("TCK-k3v-X"), None, "at least 4 chars");
    assert_eq!(ticket_dir_id("TCK-k3vi-X"), None, "i is not Crockford");
    assert_eq!(ticket_dir_id("TCK-k3v9"), None, "slug separator required");
}

/// A purged ticket's directory coming back (the purge-without-dir-removal
/// simulation: stash outside the task dir, purge, put it back) is the
/// stale-branch class TCK-0132 guards: the purge is in `_purged.log`, so
/// `ticket sync` never re-adopts it silently — the directory is a
/// conflict (and extra) until a human decides. `--keep-file` restores it
/// (a `restore` line, then the ordinary adoption with the file's
/// identity); the evolution of the TCK-0017 "adopted back" pin.
#[test]
fn purged_tickets_directory_renamed_back_is_a_conflict_until_keep_file() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let doomed = new_ticket(&mut resolved, "Purge me");
    new_ticket(&mut resolved, "Bystander");
    let dir = owned_dir(&resolved, &doomed);
    let before = std::fs::read(dir.join("ticket.md")).unwrap();
    // Stash OUTSIDE the task dir (purge removes every <id>-* directory).
    let stash = resolved.root.join("stashed-mirror-dir");
    std::fs::rename(&dir, &stash).expect("stash dir");
    delete_with(&mut resolved, &doomed, true, true, false, &mut || {
        Ok(String::new())
    })
    .expect("purge");
    let log = std::fs::read_to_string(resolved.task_dir.join("_purged.log")).expect("log");
    assert!(log.starts_with(&format!("purge {doomed} ")), "{log}");
    // The crash/orphan class: the directory returns with no ticket row.
    std::fs::rename(&stash, &dir).expect("put it back");

    let out = audit_markdown(&resolved, false);
    assert!(out.needs_attention_code(), "{}", out.markdown);
    assert!(
        out.markdown
            .contains("by another clone — --keep-db purges it here too"),
        "{}",
        out.markdown
    );
    assert!(resolved.store.get_ticket(&doomed).unwrap().is_none());

    let rel = format!(
        "{}/ticket.md",
        dir.strip_prefix(&resolved.root).unwrap().to_string_lossy()
    );
    let kept = ticket::sync::sync_full(&resolved, Some(&rel), None, false, false, false, false)
        .expect("keep-file");
    assert!(!kept.needs_attention_code(), "{}", kept.markdown);
    let log = std::fs::read_to_string(resolved.task_dir.join("_purged.log")).expect("log");
    assert!(log.contains(&format!("restore {doomed} ")), "{log}");
    // The row is back with the file's identity: same id, same title, and
    // (deterministic hashes over identical content) the same bytes.
    let ticket = resolved
        .store
        .get_ticket(&doomed)
        .unwrap()
        .unwrap_or_else(|| panic!("ticket {doomed} restored"));
    assert_eq!(ticket.title, "Purge me");
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        before,
        "identical content renders identical bytes"
    );
}
