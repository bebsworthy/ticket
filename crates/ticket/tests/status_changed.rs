//! TCK-0108 — time in status: `tickets.status_changed_at` is stamped by
//! every status change and nothing else. Covers each path that can move a
//! status (creation, `move`, `update`, a positioned board move, closed →
//! closed, reopen), the same-status writes that must NOT restamp (title,
//! description, a rank-only drag), the mirror both ways (the
//! `status_changed:` frontmatter line; import of another clone's move keeps
//! the file's stamp, a hand edit of `status:` alone stamps import time, a
//! stamp-only edit is ignored, a malformed stamp conflicts; adoption with
//! and without the line), revision coverage, the v8 backfill, and the JSON
//! list row.

use std::path::PathBuf;

use rusqlite::Connection;
use tempfile::{tempdir, TempDir};

use ticket::hashes::recompute_hashes;
use ticket::model::{StatusEntry, TicketStatus};
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{ContentTarget, NewTicket, Store, TicketPatch};
use ticket::sync::sync_with;
use ticket::task::{
    content_with, list_with, move_with, new_with, update_with, ContentOp, ListQuery,
};

/// A tempdir-backed project (registry + home), resolved fresh per call —
/// the import.rs harness shape.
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

fn stamp(resolved: &ResolvedProject, id: &str) -> String {
    resolved
        .store
        .get_ticket(id)
        .expect("get")
        .expect("row")
        .status_changed_at
}

fn update(resolved: &mut ResolvedProject, id: &str, patch: &str) {
    update_with(resolved, id, patch.as_bytes()).expect("update");
}

/// The single `<id>-*` directory under the task dir.
fn owned_dir(resolved: &ResolvedProject, id: &str) -> PathBuf {
    let prefix = format!("{id}-");
    let names: Vec<PathBuf> = std::fs::read_dir(&resolved.task_dir)
        .expect("read task dir")
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .map(|entry| entry.path())
        .collect();
    assert_eq!(names.len(), 1, "one dir for {id}: {names:?}");
    names[0].clone()
}

/// Rewrite frontmatter fields in the current canonical render (the
/// import.rs helper, trimmed): only the named lines change.
fn edit_ticket_md(dir: &std::path::Path, edits: &[(&str, &str)]) {
    let text = std::fs::read_to_string(dir.join("ticket.md")).expect("ticket.md");
    let mut out = String::new();
    let mut fence = 0;
    for line in text.split_inclusive('\n') {
        if line == "---\n" {
            fence += 1;
        }
        let edited = (fence == 1)
            .then(|| {
                edits
                    .iter()
                    .find(|(field, _)| line.starts_with(&format!("{field}:")))
            })
            .flatten();
        match edited {
            Some((field, value)) => out.push_str(&format!("{field}: {value}\n")),
            None => out.push_str(line),
        }
    }
    for (field, _) in edits {
        assert!(
            text.contains(&format!("\n{field}:")),
            "{field} not rendered"
        );
    }
    std::fs::write(dir.join("ticket.md"), out).expect("write edit");
}

// --- the write paths -------------------------------------------------------------

#[test]
fn creation_stamps_the_status_with_the_creation_time() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Fresh");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.status_changed_at, ticket.created_at);

    // A ticket created straight into a Closed status: entered == closed.
    let out = new_with(&mut resolved, "Born done", TicketStatus::Done, None, None).expect("new");
    let done = resolved
        .store
        .get_ticket(out.data["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(done.status_changed_at, done.created_at);
    assert_eq!(
        done.closed_at.as_deref(),
        Some(done.status_changed_at.as_str())
    );
}

#[test]
fn every_status_change_restamps_and_same_status_writes_keep_the_stamp() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Mover");
    let _neighbor = new_ticket(&mut resolved, "Neighbor"); // a column to reorder in
    let created = stamp(&resolved, &id);

    // Same-status writes: title, description, a rank-only drag, a no-op move.
    update(&mut resolved, &id, r#"{"title":"Mover renamed"}"#);
    content_with(
        &mut resolved,
        &id,
        ContentTarget::Desc,
        ContentOp::Set,
        b"Body.\n".as_ref(),
        false,
    )
    .expect("desc");
    update(&mut resolved, &id, r#"{"position":"bottom"}"#);
    move_with(&mut resolved, &id, TicketStatus::Todo).expect("no-op move");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_ne!(ticket.modified_at, created, "the writes landed");
    assert_eq!(
        ticket.status_changed_at, created,
        "no status change, no restamp"
    );

    // `move`: stamped with the write's own modified_at.
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let doing = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_ne!(doing.status_changed_at, created);
    assert_eq!(doing.status_changed_at, doing.modified_at);

    // `update` with a status (+ a position: the board's positioned drop).
    update(&mut resolved, &id, r#"{"status":"todo","position":"top"}"#);
    let back = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(back.status, "todo");
    assert_eq!(back.status_changed_at, back.modified_at);
    assert!(back.status_changed_at > doing.status_changed_at);

    // Close: the stamp and closed_at coincide (q-000031).
    move_with(&mut resolved, &id, TicketStatus::Canceled).expect("cancel");
    let canceled = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(
        canceled.closed_at.as_deref(),
        Some(canceled.status_changed_at.as_str())
    );

    // closed → closed (canceled → done) is a status change: restamped.
    move_with(&mut resolved, &id, TicketStatus::Done).expect("done");
    let done = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert!(done.status_changed_at > canceled.status_changed_at);
    assert_eq!(
        done.closed_at.as_deref(),
        Some(done.status_changed_at.as_str())
    );

    // Reopen: restamped, closed_at cleared.
    move_with(&mut resolved, &id, TicketStatus::Backlog).expect("reopen");
    let reopened = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert!(reopened.status_changed_at > done.status_changed_at);
    assert_eq!(reopened.closed_at, None);
}

#[test]
fn the_revision_covers_the_stamp() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Hashed");
    let mut ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    let before = ticket.revision.clone();
    ticket.status_changed_at = "2020-01-01T00:00:00Z".to_string();
    recompute_hashes(&mut ticket);
    assert_ne!(
        ticket.revision, before,
        "status_changed_at is revision-covered"
    );
}

// --- the mirror ------------------------------------------------------------------

#[test]
fn the_frontmatter_carries_the_stamp() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Mirrored");
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    let text = std::fs::read_to_string(owned_dir(&resolved, &id).join("ticket.md")).unwrap();
    assert!(
        text.contains(&format!(
            "closed:\nstatus_changed: {}\n\ntheme:",
            ticket.status_changed_at
        )),
        "the line closes the status group (the history moved to history.log, TCK-0130)\n{text}"
    );
}

#[test]
fn import_of_another_clones_move_keeps_the_files_stamp() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Pulled");
    let dir = owned_dir(&resolved, &id);
    // A git pull of a move made elsewhere: status AND stamp changed.
    edit_ticket_md(
        &dir,
        &[
            ("status", "doing"),
            ("status_changed", "2026-08-30T09:15:00Z"),
        ],
    );
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.status, "doing");
    assert_eq!(ticket.status_changed_at, "2026-08-30T09:15:00Z");
    // The regenerated file renders the imported stamp back.
    let text = std::fs::read_to_string(owned_dir(&resolved, &id).join("ticket.md")).unwrap();
    assert!(text.contains("status_changed: 2026-08-30T09:15:00Z\n"));
}

#[test]
fn a_hand_edit_of_status_alone_stamps_the_import_time() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Hand moved");
    let before = stamp(&resolved, &id);
    edit_ticket_md(&owned_dir(&resolved, &id), &[("status", "doing")]);
    sync_with(&resolved, false, false, false).expect("sync");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.status, "doing");
    assert_ne!(ticket.status_changed_at, before);
    assert_eq!(
        ticket.status_changed_at, ticket.modified_at,
        "stamped at import"
    );
}

#[test]
fn a_stamp_only_edit_is_ignored() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Stamp poke");
    let before = stamp(&resolved, &id);
    edit_ticket_md(
        &owned_dir(&resolved, &id),
        &[("status_changed", "2001-01-01T00:00:00Z")],
    );
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(
        stamp(&resolved, &id),
        before,
        "the stamp never moves without the status"
    );
}

#[test]
fn a_malformed_stamp_on_a_status_change_conflicts_and_preserves_the_file() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Bad stamp");
    let dir = owned_dir(&resolved, &id);
    edit_ticket_md(
        &dir,
        &[("status", "doing"), ("status_changed", "yesterday")],
    );
    let hand = std::fs::read(dir.join("ticket.md")).unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert!(out.markdown.contains("status_changed"), "{}", out.markdown);
    assert_eq!(
        resolved.store.get_ticket(&id).unwrap().unwrap().status,
        "todo"
    );
    assert_eq!(std::fs::read(dir.join("ticket.md")).unwrap(), hand);
}

fn hand_author(resolved: &ResolvedProject, id: &str, status: &str, extra: &str) {
    let dir = resolved.task_dir.join(format!("{id}-hand"));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let closed = if status == "done" {
        "2026-08-22T08:00:00Z"
    } else {
        ""
    };
    let sep = if closed.is_empty() { "" } else { " " };
    std::fs::write(
        dir.join("ticket.md"),
        format!(
            "---\nid: {id}\ntitle: Hand {id}\nstatus: {status}\ntheme:\nrelease:\ncreated: \
             2026-08-20T10:00:00Z\nmodified: 2026-08-21T11:30:00Z\nclosed:{sep}{closed}\n\
             {extra}revision: hand\nblocks: []\nrelated: []\n---\n\n# Description\n\nHand.\n"
        ),
    )
    .expect("ticket.md");
}

#[test]
fn adoption_preserves_the_stamp_or_defaults_like_the_backfill() {
    let sb = sandbox();
    let resolved = sb.resolved();
    hand_author(
        &resolved,
        "TCK-0001",
        "doing",
        "status_changed: 2026-08-21T09:00:00Z\n",
    );
    hand_author(&resolved, "TCK-0002", "backlog", ""); // pre-TCK-0108 file
    hand_author(&resolved, "TCK-0003", "done", ""); // pre-TCK-0108, closed
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(stamp(&resolved, "TCK-0001"), "2026-08-21T09:00:00Z");
    assert_eq!(
        stamp(&resolved, "TCK-0002"),
        "2026-08-21T11:30:00Z",
        "modified"
    );
    assert_eq!(
        stamp(&resolved, "TCK-0003"),
        "2026-08-22T08:00:00Z",
        "closed"
    );
}

// --- storage + JSON --------------------------------------------------------------

#[test]
fn the_v8_backfill_uses_closed_else_modified() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let new = |title: &str| NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: None,
        release: None,
    };
    let open = store.create_ticket("TCK", new("open")).unwrap();
    let closed = store.create_ticket("TCK", new("closed")).unwrap();
    store
        .update_ticket(
            &closed.id,
            &TicketPatch {
                status: Some(TicketStatus::Done),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    store
        .update_ticket(
            &open.id,
            &TicketPatch {
                title: Some("open, edited".into()),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    drop(store);
    // Regress to v7: the column is gone, as on a pre-TCK-0108 database.
    {
        let conn = Connection::open(tmp.path().join(".ticket").join("ticket.db")).unwrap();
        conn.execute_batch(
            "UPDATE tickets SET modified_at = '2026-08-25T10:00:00Z', closed_at = \
             CASE WHEN closed_at IS NULL THEN NULL ELSE '2026-08-24T09:00:00Z' END; \
             ALTER TABLE tickets DROP COLUMN status_changed_at; \
             ALTER TABLE tickets DROP COLUMN status_history; ALTER TABLE tickets DROP COLUMN assignee; \
             ALTER TABLE comments DROP COLUMN actor; \
             ALTER TABLE questions DROP COLUMN asked_by; \
             ALTER TABLE questions DROP COLUMN answered_by; \
             ALTER TABLE questions DROP COLUMN resolved_by; \
             ALTER TABLE questions DROP COLUMN revised_by; \
             PRAGMA user_version=7;",
        )
        .unwrap();
    }
    let store = Store::open(tmp.path()).unwrap();
    assert_eq!(store.schema_version().unwrap(), 18);
    let open = store.get_ticket(&open.id).unwrap().unwrap();
    let closed = store.get_ticket(&closed.id).unwrap().unwrap();
    assert_eq!(
        open.status_changed_at, "2026-08-25T10:00:00Z",
        "modified_at"
    );
    assert_eq!(
        closed.status_changed_at, "2026-08-24T09:00:00Z",
        "closed_at"
    );
}

#[test]
fn json_list_rows_carry_the_stamp() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Listed");
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let out = list_with(&resolved, &ListQuery::default()).expect("list");
    let row = &out.data["rows"][0];
    assert_eq!(row["id"], id.as_str());
    assert_eq!(row["status_changed_at"], stamp(&resolved, &id).as_str());
}

// ---- TCK-j36d: `closed_at` takes the entering stamp, never import time ----

fn store_with_ticket() -> (TempDir, Store, String) {
    let tmp = tempdir().expect("tempdir");
    let store = Store::open(tmp.path()).expect("open");
    let ticket = store
        .create_ticket(
            "TCK",
            NewTicket {
                title: "Closing".into(),
                status: TicketStatus::Todo,
                theme: None,
                release: None,
            },
        )
        .expect("create");
    (tmp, store, ticket.id)
}

fn status_patch(status: TicketStatus) -> TicketPatch {
    TicketPatch {
        status: Some(status),
        ..TicketPatch::default()
    }
}

fn import_move(
    store: &Store,
    id: &str,
    status: TicketStatus,
    stamp: Option<&str>,
) -> ticket::model::Ticket {
    store
        .update_ticket_imported(id, &status_patch(status), stamp, None)
        .expect("imported update")
        .1
}

const S: &str = "2026-08-30T09:15:00Z";
const S2: &str = "2026-09-02T10:00:00Z";

#[test]
fn an_imported_close_takes_the_files_stamp() {
    let (_tmp, store, id) = store_with_ticket();
    let done = import_move(&store, &id, TicketStatus::Done, Some(S));
    assert_eq!(done.status_changed_at, S);
    assert_eq!(done.closed_at.as_deref(), Some(S));
    assert_ne!(done.modified_at, S, "modified_at is still the import time");
}

#[test]
fn an_imported_history_ending_closed_sets_closed_at_to_its_last_entry() {
    let (_tmp, store, id) = store_with_ticket();
    let history = [
        StatusEntry::new("todo", "2026-08-01T00:00:00Z"),
        StatusEntry::new("done", S),
    ];
    let (_, done, _) = store
        .update_ticket_imported(&id, &status_patch(TicketStatus::Done), None, Some(&history))
        .expect("imported update");
    assert_eq!(done.status_changed_at, S);
    assert_eq!(done.closed_at.as_deref(), Some(S));
}

#[test]
fn an_imported_close_without_a_stamp_stamps_now() {
    let (_tmp, store, id) = store_with_ticket();
    let done = import_move(&store, &id, TicketStatus::Done, None);
    assert_eq!(done.closed_at.as_deref(), Some(done.modified_at.as_str()));
    assert_eq!(done.status_changed_at, done.modified_at);
}

#[test]
fn an_imported_closed_to_closed_move_refreshes_and_a_reopen_clears() {
    let (_tmp, store, id) = store_with_ticket();
    import_move(&store, &id, TicketStatus::Done, Some(S));
    let canceled = import_move(&store, &id, TicketStatus::Canceled, Some(S2));
    assert_eq!(canceled.closed_at.as_deref(), Some(S2));
    assert_eq!(canceled.status_changed_at, S2);
    let reopened = import_move(&store, &id, TicketStatus::Todo, Some(S2));
    assert_eq!(reopened.closed_at, None);
}

#[test]
fn a_history_only_import_of_a_closed_ticket_keeps_the_coincidence() {
    let (_tmp, store, id) = store_with_ticket();
    import_move(&store, &id, TicketStatus::Done, Some(S2));
    // A merged log that backdates the close: same status, new history.
    let history = [
        StatusEntry::new("todo", "2026-08-01T00:00:00Z"),
        StatusEntry::new("done", S),
    ];
    let (_, done, _) = store
        .update_ticket_imported(&id, &TicketPatch::default(), None, Some(&history))
        .expect("imported update");
    assert_eq!(done.status_changed_at, S);
    assert_eq!(done.closed_at.as_deref(), Some(S));
}

#[test]
fn a_plain_update_close_stamps_modified_at() {
    let (_tmp, store, id) = store_with_ticket();
    let (_, done) = store
        .update_ticket(&id, &status_patch(TicketStatus::Done))
        .expect("update");
    assert_eq!(done.closed_at.as_deref(), Some(done.modified_at.as_str()));
    assert_eq!(done.status_changed_at, done.modified_at);
}
