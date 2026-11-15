//! TCK-0118 — status history: `tickets.status_history` records every
//! status the ticket entered, oldest first. Covers each path that moves a
//! status (creation, `move`, `update`, a positioned board move, closed →
//! closed, reopen), the writes that must record nothing (title,
//! description, a rank-only drag, a same-status move), the legacy seed (an
//! empty history's first move keeps the status it leaves), the mirror both
//! ways (TCK-0130: `history.log`, one token per line; a pulled log
//! replaces the database's history and the stamp follows it; a
//! status-only hand edit appends; every validation rule conflicts with the
//! file preserved; a history-only edit imports and keeps `modified`; the
//! legacy `history:` block still imports, folds with a log beside it, and
//! is dropped by the regeneration), the rebuild of a database from the
//! mirror (adoption reads the log), revision coverage, and the JSON row.

use std::path::PathBuf;

use rusqlite::Connection;
use tempfile::{tempdir, TempDir};

use ticket::hashes::recompute_hashes;
use ticket::model::{StatusEntry, TicketStatus};
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::sync::sync_with;
use ticket::task::{
    content_with, list_with, move_with, new_with, update_with, ContentOp, ListQuery,
};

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

fn history(resolved: &ResolvedProject, id: &str) -> Vec<StatusEntry> {
    resolved
        .store
        .get_ticket(id)
        .expect("get")
        .expect("row")
        .status_history
}

/// The history's statuses alone (stamps are real `now`s).
fn statuses(resolved: &ResolvedProject, id: &str) -> Vec<String> {
    history(resolved, id)
        .into_iter()
        .map(|entry| entry.status)
        .collect()
}

fn update(resolved: &mut ResolvedProject, id: &str, patch: &str) {
    update_with(resolved, id, patch.as_bytes()).expect("update");
}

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

/// Rewrite the frontmatter of the current render: `fields` replace single
/// `key: value` lines; `history` (when given) replaces the whole
/// `history:` block (inserted after `status_changed:` when absent).
fn edit_ticket_md(dir: &std::path::Path, fields: &[(&str, &str)], history: Option<&[&str]>) {
    let text = std::fs::read_to_string(dir.join("ticket.md")).expect("ticket.md");
    let mut out = String::new();
    let mut fence = 0;
    let mut in_history = false;
    for line in text.split_inclusive('\n') {
        if line == "---\n" {
            fence += 1;
        }
        if fence == 1 && history.is_some() {
            if line == "history:\n" {
                in_history = true;
                continue;
            }
            if in_history && line.starts_with("- ") {
                continue;
            }
            in_history = false;
        }
        let edited = (fence == 1)
            .then(|| {
                fields
                    .iter()
                    .find(|(field, _)| line.starts_with(&format!("{field}:")))
            })
            .flatten();
        match edited {
            Some((field, value)) => out.push_str(&format!("{field}: {value}\n")),
            None => out.push_str(line),
        }
        if fence == 1 && line.starts_with("status_changed:") {
            if let Some(items) = history {
                out.push_str("history:\n");
                for item in items {
                    out.push_str(&format!("- {item}\n"));
                }
            }
        }
    }
    std::fs::write(dir.join("ticket.md"), out).expect("write edit");
}

/// Overwrite `history.log` with `lines` (each `\n`-terminated).
fn write_log(dir: &std::path::Path, lines: &[&str]) {
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(dir.join("history.log"), text).expect("write history.log");
}

fn read_log(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("history.log")).expect("history.log")
}

fn conflicts(out: &ticket::envelope::Output) -> i64 {
    out.data["counts"]["conflicts"].as_i64().expect("count")
}

// --- the write paths -------------------------------------------------------------

#[test]
fn creation_records_the_initial_status() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Fresh");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(
        ticket.status_history,
        vec![StatusEntry {
            status: "todo".into(),
            at: ticket.created_at.clone(),
            actor: None,
        }]
    );
}

/// One write of the status walk.
enum Write {
    /// `update_with` on the walker.
    Update(&'static str),
    /// `update_with` on the neighbour (a rank-only drag in its column).
    UpdateNeighbour(&'static str),
    /// `desc set` on the walker.
    Desc,
    /// `move_with` on the walker.
    Move(TicketStatus),
}

/// The walk's single source of truth for every status-moving and
/// status-neutral write path (TCK-0108 + TCK-0118 + q-000031): each step
/// names the status it leaves the ticket in, whether `status_changed_at`
/// restamps, whether `status_history` grows, and whether `closed_at` is set
/// (to the stamp) or cleared — and every step asserts all of them.
#[test]
fn the_status_walk_restamps_appends_and_tracks_closed_at_together() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Walker");
    let neighbour = new_ticket(&mut resolved, "Neighbour"); // a column to reorder in

    // (write, status after, restamped?, history appended?, closed?)
    let steps: &[(Write, &str, bool, bool, bool)] = &[
        // Status-neutral writes: nothing moves.
        (
            Write::Update(r#"{"title":"Walker renamed"}"#),
            "todo",
            false,
            false,
            false,
        ),
        (Write::Desc, "todo", false, false, false),
        (
            Write::Update(r#"{"position":"bottom"}"#),
            "todo",
            false,
            false,
            false,
        ),
        (
            Write::UpdateNeighbour(r#"{"position":"top"}"#),
            "todo",
            false,
            false,
            false,
        ),
        (Write::Move(TicketStatus::Todo), "todo", false, false, false),
        // `move`.
        (Write::Move(TicketStatus::Doing), "doing", true, true, false),
        // `update` with a status + a position: the board's positioned drop.
        (
            Write::Update(r#"{"status":"todo","position":"top"}"#),
            "todo",
            true,
            true,
            false,
        ),
        // A plain `update` close: closed_at coincides with the stamp.
        (
            Write::Update(r#"{"status":"done"}"#),
            "done",
            true,
            true,
            true,
        ),
        // closed → closed is a status change too.
        (
            Write::Move(TicketStatus::Canceled),
            "canceled",
            true,
            true,
            true,
        ),
        // Reopen: closed_at cleared.
        (
            Write::Move(TicketStatus::Backlog),
            "backlog",
            true,
            true,
            false,
        ),
        // A `move` close, then a reopen through the board's positioned drop.
        (Write::Move(TicketStatus::Done), "done", true, true, true),
        (
            Write::Update(r#"{"status":"backlog","position":"top"}"#),
            "backlog",
            true,
            true,
            false,
        ),
        // A same-status move after all that still records nothing.
        (
            Write::Move(TicketStatus::Backlog),
            "backlog",
            false,
            false,
            false,
        ),
    ];

    let mut before = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(before.status_changed_at, before.created_at);
    assert_eq!(statuses(&resolved, &id), ["todo"]);
    for (index, (write, status, restamped, appended, closed)) in steps.iter().enumerate() {
        match write {
            Write::Update(patch) => update(&mut resolved, &id, patch),
            Write::UpdateNeighbour(patch) => update(&mut resolved, &neighbour, patch),
            Write::Desc => {
                content_with(
                    &mut resolved,
                    &id,
                    ticket::store::ContentTarget::Desc,
                    ContentOp::Set,
                    &b"Body.\n"[..],
                    false,
                )
                .expect("desc");
            }
            Write::Move(to) => {
                move_with(&mut resolved, &id, *to).expect("move");
            }
        }
        let after = resolved.store.get_ticket(&id).unwrap().unwrap();
        let step = format!("step {index} ({status})");
        assert_eq!(after.status, *status, "{step}: status");

        // Column 1: the stamp.
        if *restamped {
            assert!(
                after.status_changed_at > before.status_changed_at,
                "{step}: restamped"
            );
            assert_eq!(
                after.status_changed_at, after.modified_at,
                "{step}: stamped with the write's own modified_at"
            );
        } else {
            assert_eq!(
                after.status_changed_at, before.status_changed_at,
                "{step}: no status change, no restamp"
            );
        }

        // Column 2: the history.
        if *appended {
            assert_eq!(
                after.status_history.len(),
                before.status_history.len() + 1,
                "{step}: one entry appended"
            );
            assert_eq!(
                &after.status_history[..before.status_history.len()],
                &before.status_history[..],
                "{step}: the earlier entries stay"
            );
        } else {
            assert_eq!(
                after.status_history, before.status_history,
                "{step}: history untouched"
            );
        }
        // The invariant: the last entry IS (status, status_changed_at).
        let last = after.status_history.last().unwrap();
        assert_eq!(last.status, after.status, "{step}: last entry status");
        assert_eq!(last.at, after.status_changed_at, "{step}: last entry stamp");

        // Column 3: closed_at.
        if *closed {
            assert_eq!(
                after.closed_at.as_deref(),
                Some(after.status_changed_at.as_str()),
                "{step}: closed_at coincides with the stamp"
            );
        } else {
            assert_eq!(after.closed_at, None, "{step}: open, closed_at cleared");
        }
        before = after;
    }

    assert_ne!(before.modified_at, before.created_at, "the writes landed");
    assert_eq!(
        statuses(&resolved, &id),
        ["todo", "doing", "todo", "done", "canceled", "backlog", "done", "backlog"]
    );
    assert_eq!(statuses(&resolved, &neighbour), ["todo"]);
    // The stamps never go backwards.
    let stamps: Vec<&str> = before
        .status_history
        .iter()
        .map(|e| e.at.as_str())
        .collect();
    let mut sorted = stamps.clone();
    sorted.sort();
    assert_eq!(stamps, sorted);
}

#[test]
fn a_legacy_tickets_first_move_seeds_the_status_it_leaves() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Legacy");
    // A pre-TCK-0118 row: nothing recorded, stamp from the v8 backfill.
    {
        let conn = Connection::open(resolved.root.join(".ticket").join("ticket.db")).unwrap();
        conn.execute(
            "UPDATE tickets SET status_history = NULL, status_changed_at = \
             '2026-08-20T10:00:00Z' WHERE id = ?1",
            [&id],
        )
        .unwrap();
    }
    assert!(history(&resolved, &id).is_empty());
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let entries = history(&resolved, &id);
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(
        entries[0],
        StatusEntry {
            status: "todo".into(),
            at: "2026-08-20T10:00:00Z".into(),
            actor: None,
        }
    );
    assert_eq!(entries[1].status, "doing");
}

#[test]
fn the_revision_covers_the_history() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Hashed");
    let mut ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    let before = ticket.revision.clone();
    ticket.status_history[0].at = "2001-01-01T00:00:00Z".into();
    recompute_hashes(&mut ticket);
    assert_ne!(
        ticket.revision, before,
        "status_history is revision-covered"
    );
}

// --- the mirror ------------------------------------------------------------------

#[test]
fn the_history_lives_in_history_log() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Mirrored");
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let entries = history(&resolved, &id);
    let dir = owned_dir(&resolved, &id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(!text.contains("history:"), "no block in ticket.md: {text}");
    assert!(
        text.contains(&format!("status_changed: {}\n\ntheme:", entries[1].at)),
        "{text}"
    );
    assert_eq!(
        read_log(&dir),
        format!("todo@{}\ndoing@{}\n", entries[0].at, entries[1].at)
    );
}

#[test]
fn a_legacy_ticket_renders_no_history_line() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Legacy render");
    {
        let conn = Connection::open(resolved.root.join(".ticket").join("ticket.db")).unwrap();
        conn.execute(
            "UPDATE tickets SET status_history = NULL WHERE id = ?1",
            [&id],
        )
        .unwrap();
    }
    // Any write regenerates the file.
    update(&mut resolved, &id, r#"{"title":"Legacy rerender"}"#);
    let dir = owned_dir(&resolved, &id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(!text.contains("history:"), "{text}");
    // TCK-0130: and no log — an empty history has nothing to write, and
    // the audit does not call the absent file missing.
    assert!(!dir.join("history.log").exists());
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["missing"], 0, "{}", out.markdown);
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
}

#[test]
fn a_pulled_history_replaces_the_databases_and_the_stamp_follows() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Pulled");
    let created = history(&resolved, &id)[0].at.clone();
    let dir = owned_dir(&resolved, &id);
    // Another clone moved it todo → doing → done; git pull brings both
    // files (the union-merged log arrives unordered and with a duplicate).
    let todo = format!("todo@{created}");
    edit_ticket_md(
        &dir,
        &[
            ("status", "done"),
            ("status_changed", "2099-01-02T10:00:00Z"),
        ],
        None,
    );
    write_log(
        &dir,
        &[
            &todo,
            "done@2099-01-02T10:00:00Z",
            "doing@2099-01-01T09:00:00Z",
            &todo,
        ],
    );
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.status, "done");
    assert_eq!(ticket.status_changed_at, "2099-01-02T10:00:00Z");
    assert_eq!(
        ticket
            .status_history
            .iter()
            .map(StatusEntry::token)
            .collect::<Vec<_>>(),
        [
            todo.as_str(),
            "doing@2099-01-01T09:00:00Z",
            "done@2099-01-02T10:00:00Z"
        ]
    );
    assert!(out.markdown.contains("history"), "{}", out.markdown);
    // The regeneration lands the folded log.
    assert_eq!(
        read_log(&dir),
        format!("{todo}\ndoing@2099-01-01T09:00:00Z\ndone@2099-01-02T10:00:00Z\n")
    );
}

#[test]
fn a_status_only_hand_edit_appends_an_entry() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Hand moved");
    edit_ticket_md(&owned_dir(&resolved, &id), &[("status", "doing")], None);
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(statuses(&resolved, &id), ["todo", "doing"]);
    assert_eq!(
        ticket.status_history[1].at, ticket.status_changed_at,
        "stamped at import"
    );
}

#[test]
fn a_history_only_hand_edit_imports() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Backdated");
    let dir = owned_dir(&resolved, &id);
    let modified_before = resolved.store.get_ticket(&id).unwrap().unwrap().modified_at;
    // The human records that it sat in the backlog before todo (TCK-0134:
    // adding entries is news; dropping one is a regression or divergence).
    let todo = history(&resolved, &id)[0].token();
    write_log(&dir, &["backlog@2026-08-01T09:00:00Z", &todo]);
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert!(
        out.markdown.contains("history.log · history changed"),
        "{}",
        out.markdown
    );
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(statuses(&resolved, &id), ["backlog", "todo"]);
    assert_eq!(ticket.status, "todo");
    assert_eq!(
        Some(ticket.status_changed_at.clone()),
        todo.split('@').nth(1).map(str::to_string)
    );
    // A record of past moves is not an edit of the ticket: `modified`
    // stays (the git seed must not read as "everything updated now").
    assert_eq!(ticket.modified_at, modified_before);
    // TCK-0129: `modified` is database state, never in the file.
    let text = std::fs::read_to_string(owned_dir(&resolved, &id).join("ticket.md")).unwrap();
    assert!(!text.contains("modified:"), "{text}");
}

#[test]
fn a_history_edit_beside_another_field_still_bumps_modified() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Both");
    let modified_before = resolved.store.get_ticket(&id).unwrap().unwrap().modified_at;
    let dir = owned_dir(&resolved, &id);
    edit_ticket_md(&dir, &[("title", "Both edited")], None);
    let todo = history(&resolved, &id)[0].token();
    write_log(&dir, &["backlog@2026-08-01T09:00:00Z", &todo]);
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.title, "Both edited");
    assert_eq!(statuses(&resolved, &id), ["backlog", "todo"]);
    assert_ne!(ticket.modified_at, modified_before);
}

/// (frontmatter field edits, history items, expected conflict reason).
type Case<'a> = (&'a [(&'a str, &'a str)], &'a [&'a str], &'a str);

#[test]
fn every_validation_rule_conflicts_and_preserves_the_file() {
    // TCK-0130: misordered entries are no longer a rule — the fold sorts
    // them (a union merge is ours-then-theirs by construction).
    let cases: &[Case] = &[
        (&[], &["todo"], "status@timestamp"),
        (&[], &["shipped@2026-08-01T09:00:00Z"], "shipped"),
        (&[], &["todo@yesterday"], "canonical format"),
        // `DB` is the database's own entry (TCK-0134: a log that drops it
        // is a regression/divergence, not this rule).
        (
            &[("status", "doing")],
            &["backlog@2026-08-01T09:00:00Z", "DB"],
            "does not match status: doing",
        ),
    ];
    for (fields, items, reason) in cases {
        let sb = sandbox();
        let mut resolved = sb.resolved();
        let id = new_ticket(&mut resolved, "Broken history");
        let before = history(&resolved, &id);
        let dir = owned_dir(&resolved, &id);
        edit_ticket_md(&dir, fields, None);
        let db_token = before[0].token();
        let items: Vec<&str> = items
            .iter()
            .map(|item| {
                if *item == "DB" {
                    db_token.as_str()
                } else {
                    item
                }
            })
            .collect();
        write_log(&dir, &items);
        let hand_log = std::fs::read(dir.join("history.log")).unwrap();
        let hand_md = std::fs::read(dir.join("ticket.md")).unwrap();
        let out = sync_with(&resolved, false, false, false).expect("sync");
        // A malformed log conflicts on the log alone; a unit-level reason
        // (the mismatch) names every edited file of the unit.
        let expected = if fields.is_empty() { 1 } else { 2 };
        let records = out.data["conflicts"].as_array().unwrap();
        assert_eq!(records.len(), expected, "{items:?}: {}", out.markdown);
        assert!(
            records
                .iter()
                .any(|r| r["path"].as_str().unwrap().ends_with("/history.log")),
            "{}",
            out.markdown
        );
        assert!(
            out.markdown.contains(reason),
            "{items:?} → {reason}: {}",
            out.markdown
        );
        assert_eq!(std::fs::read(dir.join("history.log")).unwrap(), hand_log);
        assert_eq!(std::fs::read(dir.join("ticket.md")).unwrap(), hand_md);
        assert_eq!(history(&resolved, &id), before, "nothing applied");
    }
}

#[test]
fn a_legacy_block_with_a_bad_item_still_conflicts() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Old broken");
    let dir = owned_dir(&resolved, &id);
    edit_ticket_md(&dir, &[], Some(&["todo@yesterday"]));
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 1, "{}", out.markdown);
    assert!(
        out.markdown.contains("canonical format"),
        "{}",
        out.markdown
    );
}

#[test]
fn a_mismatch_names_both_fixes_and_resolves_once_status_matches() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Mismatch");
    let created = history(&resolved, &id)[0].at.clone();
    let dir = owned_dir(&resolved, &id);
    let todo = format!("todo@{created}");
    // The log moved on (a pulled move); ticket.md still says todo.
    write_log(&dir, &[&todo, "doing@2099-01-01T09:00:00Z"]);
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 1, "{}", out.markdown);
    assert!(
        out.markdown
            .contains("set status: doing in ticket.md, or append todo@"),
        "{}",
        out.markdown
    );
    // The human sets the status to match: the unit imports.
    edit_ticket_md(
        &dir,
        &[
            ("status", "doing"),
            ("status_changed", "2099-01-01T09:00:00Z"),
        ],
        None,
    );
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.status, "doing");
    assert_eq!(ticket.status_changed_at, "2099-01-01T09:00:00Z");
    assert_eq!(statuses(&resolved, &id), ["todo", "doing"]);
}

#[test]
fn a_legacy_block_imports_folds_with_the_log_and_is_dropped() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Old branch");
    let created = history(&resolved, &id)[0].at.clone();
    let dir = owned_dir(&resolved, &id);
    let todo = format!("todo@{created}");
    // An old-binary branch merged in: its ticket.md carries a `history:`
    // block with a move the (clean) log does not have.
    edit_ticket_md(
        &dir,
        &[
            ("status", "doing"),
            ("status_changed", "2099-01-01T09:00:00Z"),
        ],
        Some(&[&todo, "doing@2099-01-01T09:00:00Z"]),
    );
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(statuses(&resolved, &id), ["todo", "doing"]);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(!text.contains("history:"), "block dropped: {text}");
    assert_eq!(
        read_log(&dir),
        format!("{todo}\ndoing@2099-01-01T09:00:00Z\n")
    );

    // Block plus a hand-edited log: the fold input is their union.
    edit_ticket_md(
        &dir,
        &[
            ("status", "done"),
            ("status_changed", "2099-01-03T09:00:00Z"),
        ],
        Some(&["done@2099-01-03T09:00:00Z"]),
    );
    write_log(
        &dir,
        &[
            &todo,
            "doing@2099-01-01T09:00:00Z",
            "backlog@2099-01-02T09:00:00Z",
        ],
    );
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(
        statuses(&resolved, &id),
        ["todo", "doing", "backlog", "done"]
    );
}

#[test]
fn a_database_rebuilt_from_the_mirror_reproduces_the_history() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let walked = new_ticket(&mut resolved, "Walked");
    move_with(&mut resolved, &walked, TicketStatus::Doing).expect("move");
    move_with(&mut resolved, &walked, TicketStatus::Done).expect("move");
    move_with(&mut resolved, &walked, TicketStatus::Todo).expect("reopen");
    let still = new_ticket(&mut resolved, "Still");
    let want_walked = history(&resolved, &walked);
    let want_still = history(&resolved, &still);
    let root = resolved.root.clone();
    drop(resolved);

    // A fresh clone: the database is gone, the mirror remains.
    for name in ["ticket.db", "ticket.db-wal", "ticket.db-shm"] {
        let _ = std::fs::remove_file(root.join(".ticket").join(name));
    }
    let resolved = sb.resolved();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(history(&resolved, &walked), want_walked);
    assert_eq!(history(&resolved, &still), want_still);
    let ticket = resolved.store.get_ticket(&walked).unwrap().unwrap();
    assert_eq!(ticket.status, "todo");
    assert_eq!(ticket.status_changed_at, want_walked.last().unwrap().at);
}

#[test]
fn adoption_reads_the_log_beside_a_legacy_block() {
    let sb = sandbox();
    let resolved = sb.resolved();
    let dir = resolved.task_dir.join("TCK-0001-hand");
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(
        dir.join("ticket.md"),
        "---\nid: TCK-0001\ntitle: Hand\nstatus: done\ntheme:\nrelease:\ncreated: \
         2026-08-20T10:00:00Z\nclosed: 2026-08-23T10:00:00Z\nhistory:\n\
         - todo@2026-08-20T10:00:00Z\nblocks: []\nrelated: []\n---\n\n# Description\n\nHand.\n",
    )
    .expect("ticket.md");
    write_log(
        &dir,
        &["done@2026-08-23T10:00:00Z", "doing@2026-08-21T10:00:00Z"],
    );
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    let ticket = resolved.store.get_ticket("TCK-0001").unwrap().unwrap();
    assert_eq!(
        ticket
            .status_history
            .iter()
            .map(StatusEntry::token)
            .collect::<Vec<_>>(),
        [
            "todo@2026-08-20T10:00:00Z",
            "doing@2026-08-21T10:00:00Z",
            "done@2026-08-23T10:00:00Z"
        ]
    );
    assert_eq!(ticket.status_changed_at, "2026-08-23T10:00:00Z");
    let dir = owned_dir(&resolved, "TCK-0001");
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(!text.contains("history:"), "{text}");
    assert_eq!(
        read_log(&dir),
        "todo@2026-08-20T10:00:00Z\ndoing@2026-08-21T10:00:00Z\ndone@2026-08-23T10:00:00Z\n"
    );
}

#[test]
fn adoption_conflicts_on_a_malformed_log() {
    let sb = sandbox();
    let resolved = sb.resolved();
    let dir = resolved.task_dir.join("TCK-0001-hand");
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(
        dir.join("ticket.md"),
        "---\nid: TCK-0001\ntitle: Hand\nstatus: todo\ncreated: 2026-08-20T10:00:00Z\n---\n",
    )
    .expect("ticket.md");
    write_log(&dir, &["todo@2026-08-20T10:00:00Z", "not a token"]);
    let out = sync_with(&resolved, false, false, false).expect("sync");
    let records = out.data["conflicts"].as_array().unwrap();
    assert_eq!(records.len(), 1, "{}", out.markdown);
    assert!(
        records[0]["path"]
            .as_str()
            .unwrap()
            .ends_with("TCK-0001-hand/history.log"),
        "{}",
        out.markdown
    );
    assert!(resolved.store.get_ticket("TCK-0001").unwrap().is_none());
    assert_eq!(read_log(&dir), "todo@2026-08-20T10:00:00Z\nnot a token\n");
}

#[test]
fn adoption_conflicts_on_a_history_that_ends_elsewhere() {
    let sb = sandbox();
    let resolved = sb.resolved();
    let dir = resolved.task_dir.join("TCK-0001-hand");
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(
        dir.join("ticket.md"),
        "---\nid: TCK-0001\ntitle: Hand\nstatus: doing\ntheme:\nrelease:\ncreated: \
         2026-08-20T10:00:00Z\nmodified: 2026-08-21T11:30:00Z\nclosed:\nhistory:\n\
         - todo@2026-08-20T10:00:00Z\nrevision: hand\nblocks: []\nrelated: []\n---\n\n\
         # Description\n\nHand.\n",
    )
    .expect("ticket.md");
    let out = sync_with(&resolved, false, false, false).expect("sync");
    // An un-adoptable directory lists as a conflict record (the counts
    // report it under `extra` — no row backs it).
    assert_eq!(
        out.data["conflicts"].as_array().map(Vec::len),
        Some(1),
        "{}",
        out.markdown
    );
    assert!(
        out.markdown.contains("does not match status: doing"),
        "{}",
        out.markdown
    );
}

// --- JSON ------------------------------------------------------------------------

#[test]
fn json_rows_carry_the_history() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Listed");
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let out = list_with(&resolved, &ListQuery::default()).expect("list");
    let row = &out.data["rows"][0];
    let entries = history(&resolved, &id);
    assert_eq!(row["status_history"][0]["status"], "todo");
    assert_eq!(row["status_history"][1]["status"], "doing");
    assert_eq!(row["status_history"][1]["at"], entries[1].at.as_str());
}
