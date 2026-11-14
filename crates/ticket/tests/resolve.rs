//! TCK-0018 lib-level tests: the path-form matrix (`resolve_conflict_paths`
//! and the unknown-path error listing candidates), the byte-pinned
//! suggested command strings, `--keep-file` as the guardless import (both
//! sides changed → the file wins; parse failure → hard error, nothing
//! applied), `--keep-db` as the guarded discard (lost+found capture, the
//! deleted-with-recorded-hash regeneration, questions.md pointing at
//! --keep-db), and lost+found's never-pruned guarantee. Binary-level
//! behavior (exit codes, report bytes, the picker under a pty) lives in
//! `resolve_cli.rs`.

use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

use ticket::mirror::import::ConflictRecord;
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::sync::resolve::{
    apply_keep_db, apply_keep_file, resolve_conflict_paths, resolve_lines, suggested_commands,
};
use ticket::sync::{sync_full, sync_with};
use ticket::task::new_with;

/// A tempdir-backed project (registry + home), resolved fresh per call —
/// the sync.rs harness shape.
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

fn conflict(path: &str, reason: &str) -> ConflictRecord {
    ConflictRecord {
        path: path.to_string(),
        file_hash: "ab".to_string(),
        db_rev: "cd".to_string(),
        reason: reason.to_string(),
        duplicate: None,
        regressed: None,
    }
}

/// Move the database side under the conflict fixture's feet WITHOUT a
/// regeneration (the foreign-tool shape): a direct store write bumps the
/// revision while the file keeps its hand-edited bytes.
fn db_side_moves(resolved: &ResolvedProject, id: &str) {
    resolved
        .store
        .conn()
        .execute(
            "UPDATE tickets SET release = 9, modified_at = '2026-08-24T10:00:00Z', \
             revision = 'ffffffffffffffff' WHERE id = ?1",
            [id],
        )
        .expect("db-side move");
}

/// Replace the description block of a rendered ticket.md (keeps the
/// frontmatter parseable).
fn edit_description(resolved: &ResolvedProject, id: &str, description: &str) {
    let dir = owned_dir(resolved, id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    let (front, _) = text
        .split_once("\n# Description\n")
        .expect("description heading");
    std::fs::write(
        dir.join("ticket.md"),
        format!("{front}\n# Description\n\n{description}"),
    )
    .unwrap();
}

/// The revision column of one ticket row.
fn revision_of(resolved: &ResolvedProject, id: &str) -> String {
    resolved
        .store
        .conn()
        .query_row("SELECT revision FROM tickets WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .unwrap()
}

// --- path forms ---------------------------------------------------------------------

#[test]
fn path_forms_resolve_against_the_current_conflicts() {
    let conflicts = vec![
        conflict(
            "docs/tasks/TCK-0001-Alpha/ticket.md",
            "both sides changed since the last generation (database revision a)",
        ),
        conflict(
            "docs/tasks/TCK-0001-Alpha/spec.md",
            "both sides changed since the last generation (database revision a)",
        ),
        conflict(
            "docs/tasks/TCK-0002-Beta/ticket.md",
            "deleted while its generated hash is recorded — never resurrected; --keep-db \
             regenerates it",
        ),
    ];
    // Exact relative path.
    assert_eq!(
        resolve_conflict_paths("docs/tasks/TCK-0001-Alpha/spec.md", &conflicts).unwrap(),
        vec!["docs/tasks/TCK-0001-Alpha/spec.md".to_string()]
    );
    // `<ID>:<basename>`.
    assert_eq!(
        resolve_conflict_paths("TCK-0001:spec.md", &conflicts).unwrap(),
        vec!["docs/tasks/TCK-0001-Alpha/spec.md".to_string()]
    );
    // `<ID>:*` — every current conflict of that ticket, in order.
    assert_eq!(
        resolve_conflict_paths("TCK-0001:*", &conflicts).unwrap(),
        vec![
            "docs/tasks/TCK-0001-Alpha/ticket.md".to_string(),
            "docs/tasks/TCK-0001-Alpha/spec.md".to_string(),
        ]
    );
    // A full id is required: prefixes never glob across tickets.
    assert!(resolve_conflict_paths("TCK-000:*", &conflicts).is_err());
    // Unknown basename.
    assert!(resolve_conflict_paths("TCK-0001:questions.md", &conflicts).is_err());
    // Unknown exact path.
    assert!(resolve_conflict_paths("docs/tasks/README.md", &conflicts).is_err());
}

#[test]
fn unknown_path_lists_the_candidates() {
    let conflicts = vec![
        conflict("docs/tasks/TCK-0042-Slug/ticket.md", "both sides changed"),
        conflict("docs/tasks/TCK-0042-Slug/spec.md", "both sides changed"),
    ];
    let err =
        resolve_conflict_paths("docs/tasks/TCK-9999-Elsewhere/ticket.md", &conflicts).unwrap_err();
    assert_eq!(err.kind, ticket::error::ErrorKind::NotFound);
    assert_eq!(
        err.message,
        "no current conflict matches 'docs/tasks/TCK-9999-Elsewhere/ticket.md' — candidates: \
         docs/tasks/TCK-0042-Slug/ticket.md · docs/tasks/TCK-0042-Slug/spec.md"
    );
    // And with no conflicts at all, the message says so instead of an
    // empty list.
    let err = resolve_conflict_paths("TCK-0042:*", &[]).unwrap_err();
    assert!(err
        .message
        .contains("candidates: none — the project has no unresolved conflicts"));
}

/// The golden-pinned command strings (the non-TTY listing, `--json`
/// suggestions, and the skill's relayed commands are all these bytes).
#[test]
fn suggested_commands_are_the_pinned_strings() {
    assert_eq!(
        suggested_commands("docs/tasks/TCK-0042-Full_Path/ticket.md"),
        (
            "ticket sync --keep-file docs/tasks/TCK-0042-Full_Path/ticket.md".to_string(),
            "ticket sync --keep-db  TCK-0042:ticket.md".to_string(),
        )
    );
    // The two report lines, exactly as the spec block renders them.
    assert_eq!(
        resolve_lines("docs/tasks/TCK-0042-Full_Path/ticket.md"),
        [
            "      resolve: ticket sync --keep-file docs/tasks/TCK-0042-Full_Path/ticket.md"
                .to_string(),
            "            or ticket sync --keep-db  TCK-0042:ticket.md".to_string(),
        ]
    );
}

// --- the three-way matrix ------------------------------------------------------------

/// Both sides changed + `--keep-file`: the file wins — the DB absorbs the
/// edit through the normal helpers, the file lands canonical, a second
/// audit is clean, and the content is searchable (FTS ran).
#[test]
fn keep_file_force_imports_over_a_moved_database() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Both sides");
    edit_description(&resolved, &id, "The hand side wins.\n");
    db_side_moves(&resolved, &id);
    let dir = owned_dir(&resolved, &id);
    let rel = format!("docs/tasks/{id}-Both_Sides/ticket.md");

    // The conflict exists first (recomputed on demand by plain sync).
    let out = sync_with(&resolved, false, false, false).expect("audit");
    assert_eq!(out.data["counts"]["conflicts"], 1);
    assert!(out.needs_attention_code());

    let note = apply_keep_file(&resolved, &rel).expect("force import");
    assert_eq!(note.path, rel);
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.description, "The hand side wins.\n");
    // The FILE side wins wholesale: the DB-side release edit (9) is the
    // losing side and reverts to the file's bare `release:`.
    assert_eq!(
        ticket.release, None,
        "the file side wins every field it carries"
    );
    // The file is canonical again (hash recorded → clean).
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(text.contains("The hand side wins."));
    // FTS ran through the normal content pipeline.
    let hits = resolved
        .store
        .search_fts("\"hand side wins\"", &[])
        .expect("search");
    assert!(hits.iter().any(|hit| hit.ticket_id == id), "{hits:?}");
    // And the follow-up audit is clean (exit 0).
    let out = sync_with(&resolved, false, false, false).expect("audit");
    assert_eq!(
        out.data["counts"],
        serde_json::json!({"conflicts": 0, "missing": 0, "extra": 0, "clean": 1})
    );
    assert!(!out.needs_attention_code());
}

/// Both sides changed + `--keep-db`: the database wins — the hand edit is
/// archived to lost+found BEFORE the canonical render overwrites the file,
/// and the follow-up audit is clean.
#[test]
fn keep_db_archives_then_regenerates() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Both sides db");
    edit_description(&resolved, &id, "The discarded hand edit.\n");
    db_side_moves(&resolved, &id);
    let rel = format!("docs/tasks/{id}-Both_Sides_Db/ticket.md");

    let note = apply_keep_db(&resolved, &rel).expect("keep db");
    let archive = note.archived_to.expect("archived");
    assert!(
        archive.starts_with(&format!(".ticket/lost+found/{id}-ticket-")),
        "{archive}"
    );
    assert!(archive.ends_with(".md"));
    // The archived bytes are exactly the hand edit.
    let archived = std::fs::read_to_string(resolved.root.join(&archive)).unwrap();
    assert!(archived.contains("The discarded hand edit."));
    // The file is the canonical regenerate of the database side.
    let text = std::fs::read_to_string(owned_dir(&resolved, &id).join("ticket.md")).unwrap();
    assert!(!text.contains("The discarded hand edit."));
    assert!(
        text.contains("release: 9"),
        "rendered from DB truth: {text}"
    );
    let out = sync_with(&resolved, false, false, false).expect("audit");
    assert_eq!(out.data["counts"]["conflicts"], 0);
    assert!(!out.needs_attention_code());
}

/// Parse failure during `--keep-file`: hard error, NOTHING applied — the
/// DB revision is untouched and the file keeps its bytes.
#[test]
fn keep_file_on_unparsable_file_applies_nothing() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Broken force");
    let dir = owned_dir(&resolved, &id);
    let hand_edit = b"---\nid: hand\n---\nNOT A VALID FRONTMATTER\n";
    std::fs::write(dir.join("ticket.md"), hand_edit).expect("hand edit");
    let revision_before = revision_of(&resolved, &id);
    let rel = format!("docs/tasks/{id}-Broken_Force/ticket.md");

    let err = apply_keep_file(&resolved, &rel).expect_err("hard error");
    assert!(err.message.contains("frontmatter"), "{}", err.message);
    assert_eq!(
        revision_of(&resolved, &id),
        revision_before,
        "nothing applied"
    );
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        hand_edit,
        "file untouched"
    );
    // The conflict is still standing.
    let out = sync_with(&resolved, false, false, false).expect("audit");
    assert_eq!(out.data["counts"]["conflicts"], 1);
}

// --- the named deleted-with-recorded-hash case ----------------------------------------

/// A file deleted while its hash is recorded: `--keep-db` regenerates it
/// (nothing to archive), `--keep-file` errors pointing at `--keep-db`.
#[test]
fn deleted_with_recorded_hash_resolves_both_ways() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Half deleted");
    let dir = owned_dir(&resolved, &id);
    std::fs::remove_file(dir.join("spec.md")).expect("hand delete");
    let rel = format!("docs/tasks/{id}-Half_Deleted/spec.md");

    // keep-file: nothing to import — the error names --keep-db.
    let err = apply_keep_file(&resolved, &rel).expect_err("nothing to import");
    assert!(
        err.message.contains("there is nothing to import"),
        "{}",
        err.message
    );
    assert!(
        err.message.contains(&format!("--keep-db {id}:spec.md")),
        "{}",
        err.message
    );
    assert!(!dir.join("spec.md").exists(), "still deleted");

    // keep-db: regenerated from the database.
    let note = apply_keep_db(&resolved, &rel).expect("keep db");
    assert_eq!(note.archived_to, None, "no bytes existed to archive");
    let spec = std::fs::read_to_string(dir.join("spec.md")).expect("regenerated");
    assert!(spec.is_empty(), "the stored spec was empty");
    let out = sync_with(&resolved, false, false, false).expect("audit");
    assert_eq!(out.data["counts"]["conflicts"], 0);
    assert!(!out.needs_attention_code());
}

// --- questions.md ---------------------------------------------------------------------

/// A hand-edited questions.md conflicts (Q-034): `--keep-file` refuses
/// (never imported, the error points at --keep-db), `--keep-db` archives
/// and regenerates the view.
#[test]
fn questions_md_keep_file_refuses_and_keep_db_regenerates() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Questioned");
    let dir = owned_dir(&resolved, &id);
    let hand_edit = "<!-- hand-edited view -->\n";
    std::fs::write(dir.join("questions.md"), hand_edit).expect("hand edit");
    let rel = format!("docs/tasks/{id}-Questioned/questions.md");

    let err = apply_keep_file(&resolved, &rel).expect_err("never imported");
    assert!(err.message.contains("never imported"), "{}", err.message);
    assert!(err.message.contains("--keep-db"), "{}", err.message);
    assert_eq!(
        std::fs::read(dir.join("questions.md")).unwrap(),
        hand_edit.as_bytes()
    );

    let note = apply_keep_db(&resolved, &rel).expect("keep db");
    let archive = note.archived_to.expect("archived");
    assert!(
        archive.starts_with(&format!(".ticket/lost+found/{id}-questions-")),
        "{archive}"
    );
    assert_eq!(
        std::fs::read_to_string(resolved.root.join(&archive)).unwrap(),
        hand_edit
    );
    let text = std::fs::read_to_string(dir.join("questions.md")).unwrap();
    assert!(text.contains("_None._"), "regenerated view: {text}");
}

// --- lost+found -----------------------------------------------------------------------

/// lost+found is never pruned: repeated syncs (with and without --repair)
/// leave every archive in place, and a same-second re-archive takes a
/// numeric suffix instead of overwriting.
#[test]
fn lost_and_found_is_never_pruned_and_never_overwrites() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Archived twice");
    let rel = format!("docs/tasks/{id}-Archived_Twice/ticket.md");

    let first = apply_keep_db(&resolved, &rel).expect("first keep db");
    // Re-create a conflict and resolve again inside the same second.
    edit_description(&resolved, &id, "Second hand edit.\n");
    db_side_moves(&resolved, &id);
    let second = apply_keep_db(&resolved, &rel).expect("second keep db");
    let a = first.archived_to.unwrap();
    let b = second.archived_to.unwrap();
    assert_ne!(a, b, "same-second archives do not collide");
    assert!(resolved.root.join(&a).is_file());
    assert!(resolved.root.join(&b).is_file());

    for _ in 0..2 {
        sync_full(&resolved, None, None, false, true, false, false).expect("repair sync");
    }
    assert!(resolved.root.join(&a).is_file(), "never pruned");
    assert!(resolved.root.join(&b).is_file(), "never pruned");
}

/// The full engine through the lib: flags compose in one run — the
/// keep-file side imports, the keep-db side archives + regenerates, and
/// the report carries both (`imported:` and `kept db:` lines) landing
/// clean at exit 0.
#[test]
fn flags_compose_in_one_run() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let a = new_ticket(&mut resolved, "File wins");
    let b = new_ticket(&mut resolved, "Db wins");
    edit_description(&resolved, &a, "Imported by flag.\n");
    db_side_moves(&resolved, &a);
    edit_description(&resolved, &b, "Discarded by flag.\n");
    db_side_moves(&resolved, &b);

    let out = sync_full(
        &resolved,
        Some(format!("{a}:ticket.md").as_str()),
        Some(format!("{b}:*").as_str()),
        false,
        false,
        false,
        false,
    )
    .expect("composed run");
    assert!(
        !out.needs_attention_code(),
        "everything resolved: {}",
        out.markdown
    );
    // The keep-file side reverted the DB-side release edit too (the file's
    // bare `release:` is the winning field), so the note names release.
    assert!(out.markdown.contains(&format!(
        "  imported: 1  docs/tasks/{a}-File_Wins/ticket.md · release changed · \
                   desc 0→1 lines"
    )));
    assert!(out.markdown.contains(&format!(
        "  kept db:  1  docs/tasks/{b}-Db_Wins/ticket.md · hand edit archived to \
         .ticket/lost+found/{b}-ticket-"
    )));
    assert!(out
        .markdown
        .contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 2"));
    assert_eq!(
        out.data["resolutions"]["kept_file"],
        serde_json::json!([format!("docs/tasks/{a}-File_Wins/ticket.md")])
    );
    let kept_db = out.data["resolutions"]["kept_db"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(kept_db.len(), 1);
    assert_eq!(
        kept_db[0]["path"],
        format!("docs/tasks/{b}-Db_Wins/ticket.md").as_str()
    );
    assert!(kept_db[0]["archived_to"]
        .as_str()
        .unwrap()
        .starts_with(&format!(".ticket/lost+found/{b}-ticket-")));
}

// --- both flags on one path -----------------------------------------------------------

/// The same path in both flags is refused: one path cannot keep both
/// sides.
#[test]
fn both_flags_on_one_path_is_an_error() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Both flags");
    edit_description(&resolved, &id, "Ambiguous.\n");
    db_side_moves(&resolved, &id);
    let err = sync_full(
        &resolved,
        Some(format!("{id}:*").as_str()),
        Some(format!("{id}:ticket.md").as_str()),
        false,
        false,
        false,
        false,
    )
    .expect_err("refused");
    assert!(err.message.contains("cannot keep both"), "{}", err.message);
    // Nothing was applied.
    let out = sync_with(&resolved, false, false, false).expect("audit");
    assert_eq!(out.data["counts"]["conflicts"], 1);
}

/// TCK-0128: the `<ID>:` form takes a legacy id (any case) — it resolves
/// through the alias table onto the migrated ticket's conflict.
#[test]
fn keep_spec_resolves_a_legacy_alias() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Aliased conflict");
    resolved.store.record_alias("TCK-0042", &id).expect("alias");
    edit_description(&resolved, &id, "Discarded via the old id.\n");
    db_side_moves(&resolved, &id);
    let out = sync_full(
        &resolved,
        None,
        Some("tck-0042:ticket.md"),
        false,
        false,
        false,
        false,
    )
    .expect("keep-db by legacy id");
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    assert_eq!(
        out.data["resolutions"]["kept_db"][0]["path"],
        format!("docs/tasks/{id}-Aliased_Conflict/ticket.md").as_str()
    );
}
