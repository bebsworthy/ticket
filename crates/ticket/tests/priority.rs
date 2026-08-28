//! TCK-0041 integration: the priority axis end to end — store round-trip
//! and CHECK, the revision contract (priority is hashed metadata), patch
//! and CLI validation surfaces, `ticket list` filter + urgency sort, the
//! v3→v4 in-place migration, and the mirror round-trip (rendered word,
//! absent line on pre-priority files, hand-edit auto-import).

use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

use ticket::hashes::{recompute_hashes, revision as revision_of};
use ticket::mirror::{regenerate_ticket, render_ticket_md};
use ticket::model::{Priority, TicketStatus};
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{Store, TicketSort};
use ticket::task::{list_with, new_with, parse_patch, priority_with, ListQuery};

/// A tempdir-backed project (registry + home), resolved fresh per call —
/// the mirror.rs Sandbox shape.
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

    /// One ticket's `ticket.md`, located by id prefix (e.g. `TCK-0002`).
    fn ticket_md(&self, id: &str) -> PathBuf {
        let dir = self.project_path.join("docs/tasks");
        std::fs::read_dir(&dir)
            .expect("task dir")
            .filter_map(Result::ok)
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{id}-"))
            })
            .unwrap_or_else(|| panic!("mirror dir for {id}"))
            .path()
            .join("ticket.md")
    }
}

fn seeded() -> Sandbox {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    new_with(
        &mut resolved,
        "Urgent thing",
        TicketStatus::Todo,
        None,
        None,
        Priority::Urgent,
    )
    .expect("new 1");
    new_with(
        &mut resolved,
        "Plain thing",
        TicketStatus::Todo,
        None,
        None,
        Priority::None_,
    )
    .expect("new 2");
    new_with(
        &mut resolved,
        "High thing",
        TicketStatus::Todo,
        None,
        None,
        Priority::High,
    )
    .expect("new 3");
    new_with(
        &mut resolved,
        "Another plain",
        TicketStatus::Todo,
        None,
        None,
        Priority::None_,
    )
    .expect("new 4");
    new_with(
        &mut resolved,
        "Low thing",
        TicketStatus::Todo,
        None,
        None,
        Priority::Low,
    )
    .expect("new 5");
    sb
}

fn list_ids(out: &ticket::envelope::Output) -> Vec<String> {
    out.markdown
        .lines()
        .filter(|line| line.starts_with("| TCK-"))
        .map(|line| line[2..11].trim_end().to_string())
        .collect()
}

// --- store -------------------------------------------------------------------------

#[test]
fn create_carries_priority_and_defaults_to_none() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let out = new_with(
        &mut resolved,
        "U",
        TicketStatus::Todo,
        None,
        None,
        Priority::Urgent,
    )
    .expect("new");
    assert!(out.markdown.starts_with("TCK-0001"), "{}", out.markdown);
    let urgent = resolved.store.get_ticket("TCK-0001").unwrap().unwrap();
    assert_eq!(urgent.priority, "urgent");

    let plain = new_with(
        &mut resolved,
        "P",
        TicketStatus::Todo,
        None,
        None,
        Priority::None_,
    )
    .expect("new 2");
    assert!(
        !plain.markdown.contains("priority:"),
        "none renders nothing in show output: {}",
        plain.markdown
    );
}

#[test]
fn schema_check_rejects_unknown_words_written_directly() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    new_with(
        &mut resolved,
        "T",
        TicketStatus::Todo,
        None,
        None,
        Priority::None_,
    )
    .unwrap();
    // The CHECK is the last-resort backstop behind the validated write
    // paths: raw SQL with a foreign word must not stick.
    let err = resolved.store.conn().execute(
        "UPDATE tickets SET priority = 'asap' WHERE id = 'TCK-0001'",
        (),
    );
    assert!(err.is_err(), "CHECK constraint must reject 'asap'");
}

#[test]
fn priority_change_moves_revision_not_doc_hashes_and_reports_changed() {
    let sb = seeded();
    let mut resolved = sb.resolved();
    let before = resolved.store.get_ticket("TCK-0002").unwrap().unwrap();
    let out = priority_with(&mut resolved, "TCK-0002", Priority::High).expect("priority");
    let after = resolved.store.get_ticket("TCK-0002").unwrap().unwrap();

    assert_eq!(after.priority, "high");
    assert_ne!(
        after.revision, before.revision,
        "priority is hashed metadata"
    );
    assert_eq!(after.desc_hash, before.desc_hash);
    assert_eq!(after.spec_hash, before.spec_hash);
    assert!(
        out.markdown.contains("changed: priority: none -> high"),
        "changed line names the field:\n{}",
        out.markdown
    );
    // The rendered meta line carries the word only when set (additive).
    assert!(out.markdown.contains("priority: high"), "{}", out.markdown);

    // A repeat of the same level is a no-op: no write, no changed lines.
    let again = priority_with(&mut resolved, "TCK-0002", Priority::High).expect("again");
    assert!(!again.markdown.contains("changed:"), "{}", again.markdown);
}

#[test]
fn parse_patch_validates_the_priority_word_like_status() {
    let err = parse_patch(r#"{"priority":"asap"}"#).expect_err("invalid word");
    assert!(err.message.contains("invalid priority"), "{}", err.message);
    assert!(
        err.message.contains("urgent|high|medium|low|none"),
        "{}",
        err.message
    );

    let patch = parse_patch(r#"{"priority":"urgent"}"#).expect("valid");
    assert_eq!(patch.priority, Some(Priority::Urgent));
    // Absent key keeps; there is no null form — `none` is the clear.
    let patch = parse_patch(r#"{"title":"x"}"#).expect("absent");
    assert_eq!(patch.priority, None);
    assert!(
        parse_patch(r#"{"priority":null}"#).is_err(),
        "null is not the clear"
    );
}

// --- list --------------------------------------------------------------------------

#[test]
fn list_sorts_by_urgency_with_none_last_and_num_ties() {
    let sb = seeded();
    let resolved = sb.resolved();
    let out = list_with(
        &resolved,
        &ListQuery {
            sort: TicketSort::Priority,
            ..ListQuery::default()
        },
    )
    .expect("list");
    // urgent first, none last, ties by num (Plain=2 before Another=4).
    assert_eq!(
        list_ids(&out),
        vec!["TCK-0001", "TCK-0003", "TCK-0005", "TCK-0002", "TCK-0004"],
        "urgency order with none last:\n{}",
        out.markdown
    );

    // The default stays creation order.
    let out = list_with(&resolved, &ListQuery::default()).expect("default list");
    assert_eq!(
        list_ids(&out),
        vec!["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004", "TCK-0005"]
    );
}

#[test]
fn list_filters_by_priority_word_and_rejects_unknown_ones() {
    let sb = seeded();
    let resolved = sb.resolved();
    let out = list_with(
        &resolved,
        &ListQuery {
            priority: Some("high".to_string()),
            ..ListQuery::default()
        },
    )
    .expect("list");
    assert_eq!(list_ids(&out), vec!["TCK-0003"], "{}", out.markdown);

    let err = list_with(
        &resolved,
        &ListQuery {
            priority: Some("asap".to_string()),
            ..ListQuery::default()
        },
    )
    .expect_err("invalid word");
    assert!(err.message.contains("invalid priority"), "{}", err.message);
}

// --- migration ---------------------------------------------------------------------

#[test]
fn v3_database_migrates_in_place_and_rows_default_to_none() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    new_with(
        &mut resolved,
        "Old row",
        TicketStatus::Todo,
        None,
        None,
        Priority::High,
    )
    .unwrap();
    drop(resolved);

    // Regress to v3: drop the column, rewind the version marker.
    {
        let store = Store::open(&sb.project_path).unwrap();
        store
            .conn()
            .execute_batch("ALTER TABLE tickets DROP COLUMN priority; PRAGMA user_version=3;")
            .expect("regress to v3");
    }

    let store = Store::open(&sb.project_path).expect("reopen migrates");
    assert_eq!(store.schema_version().unwrap(), 4);
    let row = store.get_ticket("TCK-0001").unwrap().expect("row exists");
    assert_eq!(row.priority, "none", "existing rows backfill to none");
}

// --- mirror ------------------------------------------------------------------------

#[test]
fn mirror_renders_the_priority_word_and_round_trips() {
    let sb = seeded();
    let mut resolved = sb.resolved();
    priority_with(&mut resolved, "TCK-0002", Priority::Medium).expect("set");
    regenerate_ticket(&resolved, "TCK-0002").expect("regen");
    let ticket_md = std::fs::read_to_string(sb.ticket_md("TCK-0002")).unwrap();
    assert!(
        ticket_md.contains("\npriority: medium\n"),
        "frontmatter carries the word:\n{ticket_md}"
    );

    // The renderer always spells the word, `none` included.
    let ticket = resolved.store.get_ticket("TCK-0001").unwrap().unwrap();
    assert!(render_ticket_md(&ticket, &[], &[]).contains("\npriority: urgent\n"));
    let ticket = resolved.store.get_ticket("TCK-0002").unwrap().unwrap();
    assert!(render_ticket_md(&ticket, &[], &[]).contains("\npriority: medium\n"));
}

#[test]
fn pre_priority_mirror_file_imports_as_none_without_conflict() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    new_with(
        &mut resolved,
        "Ancient",
        TicketStatus::Todo,
        None,
        None,
        Priority::None_,
    )
    .unwrap();
    regenerate_ticket(&resolved, "TCK-0001").expect("regen");

    // Hand-write the pre-TCK-0041 shape: same file minus the priority line.
    let path = sb.ticket_md("TCK-0001");
    let text = std::fs::read_to_string(&path).unwrap();
    let old_format = text.replace("priority: none\n", "");
    assert_ne!(old_format, text, "fixture must contain the line");
    std::fs::write(&path, old_format).expect("write old format");

    // The next mutation's import pass absorbs the file: priority imports
    // as none (no conflict), and regeneration re-adds the line.
    let out = priority_with(&mut resolved, "TCK-0001", Priority::Low).expect("mutate");
    assert!(
        !out.warnings.iter().any(|w| w.contains("conflict")),
        "absent line is not a conflict: {:?}",
        out.warnings
    );
    let after = resolved.store.get_ticket("TCK-0001").unwrap().unwrap();
    assert_eq!(after.priority, "low");
    let regenerated = std::fs::read_to_string(&path).unwrap();
    assert!(regenerated.contains("priority: low\n"), "{regenerated}");
}

#[test]
fn hand_edited_priority_auto_imports_into_the_database() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    new_with(
        &mut resolved,
        "Hand edited",
        TicketStatus::Todo,
        None,
        None,
        Priority::None_,
    )
    .unwrap();
    regenerate_ticket(&resolved, "TCK-0001").expect("regen");

    let path = sb.ticket_md("TCK-0001");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        text.replace("priority: none\n", "priority: urgent\n"),
    )
    .unwrap();

    // Any mutation's pre-op import pass applies the hand edit first; the
    // same-level command is then a no-op, so the import is the only change.
    let out = priority_with(&mut resolved, "TCK-0001", Priority::Urgent).expect("mutate");
    assert!(
        out.notes.iter().any(|n| n.contains("priority")),
        "the import note names the field: {:?}",
        out.notes
    );
    let after = resolved.store.get_ticket("TCK-0001").unwrap().unwrap();
    assert_eq!(after.priority, "urgent");
}

// --- revision contract --------------------------------------------------------------

#[test]
fn revision_meta_stream_includes_priority() {
    let mut base = ticket::model::Ticket {
        id: "TCK-0001".to_string(),
        num: 1,
        title: "T".to_string(),
        status: "todo".to_string(),
        theme: None,
        release: None,
        priority: "none".to_string(),
        created_at: "2026-08-24T10:00:00Z".to_string(),
        modified_at: "2026-08-24T10:00:00Z".to_string(),
        closed_at: None,
        desc_hash: "d".to_string(),
        spec_hash: "s".to_string(),
        revision: String::new(),
        description: String::new(),
        spec: String::new(),
        deleted_at: None,
    };
    recompute_hashes(&mut base);
    let none_rev = revision_of(&base);
    let mut urgent = base.clone();
    urgent.priority = "urgent".to_string();
    let urgent_rev = revision_of(&urgent);
    assert_ne!(
        none_rev, urgent_rev,
        "priority participates in the revision"
    );

    // The doc-hash inputs are untouched by a priority flip (anchors safe).
    assert_eq!(base.desc_hash, urgent.desc_hash);
    assert_eq!(base.spec_hash, urgent.spec_hash);
}
