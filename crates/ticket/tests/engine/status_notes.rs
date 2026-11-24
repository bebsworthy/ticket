//! TCK-s19b: reason notes on status changes — the write (with the change,
//! on the current entry, refused as a whole), the reads (show, mutation,
//! history row), the mirror, and two clones: replay, the folded duplicate
//! close, and the lines of the versions beside it.

use crate::common;
use common::{commit_all, git, new_ticket, new_ticket_as, owned_dir, pull, Sandbox, TwoClones};

use std::path::Path;

use serde_json::{json, Value};

use ticket::envelope::Output;
use ticket::error::ErrorKind;
use ticket::model::{Ticket, TicketStatus};
use ticket::project::resolution::ResolvedProject;
use ticket::sync::sync_with;
use ticket::task::{
    delete_with,
    history::{history_with, HistoryQuery},
    move_reasoned_with, move_with, restore_with, show_with, update_with,
};

// --- harness -------------------------------------------------------------------------

fn stored(resolved: &ResolvedProject, id: &str) -> Ticket {
    resolved.store.get_ticket(id).unwrap().unwrap()
}

fn mv(resolved: &mut ResolvedProject, id: &str, status: TicketStatus, why: &str) -> Output {
    move_reasoned_with(resolved, id, status, None, Some(why)).expect("move")
}

/// `(status, since, text)` of every note, oldest first.
fn notes(resolved: &ResolvedProject, id: &str) -> Vec<(String, String, String)> {
    resolved
        .store
        .status_notes(&stored(resolved, id))
        .unwrap()
        .into_iter()
        .map(|note| (note.status, note.since, note.text))
        .collect()
}

fn texts(resolved: &ResolvedProject, id: &str) -> Vec<String> {
    notes(resolved, id).into_iter().map(|note| note.2).collect()
}

fn log(resolved: &ResolvedProject, id: &str) -> String {
    std::fs::read_to_string(owned_dir(resolved, id).join("discussion.jsonl")).unwrap_or_default()
}

/// Everything a refused write could have touched.
fn snapshot(sb: &Sandbox) -> String {
    format!(
        "{}\n{:?}",
        common::api::dump_db_raw(sb.root()),
        common::api::dump_mirror_tree(sb.task_dir())
    )
}

// --- writing ---------------------------------------------------------------------------

#[test]
fn a_reason_is_a_note_on_the_entry_the_move_made() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    let out = mv(
        &mut resolved,
        &id,
        TicketStatus::Doing,
        "  the API is late ",
    );
    let ticket = stored(&resolved, &id);
    let since = ticket.status_changed_at.clone();
    assert_eq!(
        notes(&resolved, &id),
        [("doing".into(), since.clone(), "the API is late".into())]
    );
    // One v3 line in the log that names the entry.
    let log = log(&resolved, &id);
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(log.starts_with("{\"v\":3,"), "{log}");
    assert!(
        log.contains(&format!("\"op\":\"status.note\",\"id\":\"doing@{since}\"")),
        "{log}"
    );
    // The mutation shows it, in both outputs.
    assert!(
        out.markdown.contains("\nreason: the API is late"),
        "{}",
        out.markdown
    );
    let shown = &out.data["status_notes"][0];
    assert_eq!(shown["text"], "the API is late");
    assert_eq!(shown["status"], "doing");
    assert_eq!(shown["since"], since.as_str());
    // The move itself is what it is without a reason.
    assert_eq!(ticket.status_history.len(), 2);

    // Next status: the note stays on its entry, and the current one has none.
    let out = move_with(&mut resolved, &id, TicketStatus::Done).unwrap();
    assert!(!out.markdown.contains("reason:"), "{}", out.markdown);
    assert_eq!(out.data["status_notes"][0]["status"], "doing");
    // Show says the same; a ticket without notes has no key.
    let show = show_with(&mut resolved, &id).unwrap();
    assert_eq!(show.data["status_notes"], out.data["status_notes"]);
    assert!(!show.markdown.contains("reason:"), "{}", show.markdown);
    let plain = new_ticket(&mut resolved, "Plain");
    let show = show_with(&mut resolved, &plain).unwrap();
    assert!(show.data.get("status_notes").is_none());
}

#[test]
fn a_reason_with_the_current_status_goes_on_the_current_entry() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    move_with(&mut resolved, &id, TicketStatus::Doing).unwrap();
    let before = stored(&resolved, &id);
    ticket::clock::advance_for_tests(5);
    let out = mv(&mut resolved, &id, TicketStatus::Doing, "first");
    let after = stored(&resolved, &id);
    assert_eq!(after.status_history, before.status_history);
    assert_eq!(after.status_changed_at, before.status_changed_at);
    assert_eq!(after.revision, before.revision, "like a comment");
    assert!(after.modified_at > before.modified_at);
    assert_eq!(
        out.data["ticket"]["modified_at"],
        after.modified_at.as_str()
    );
    // A second one is added, not replaced; the patch key is the same note.
    ticket::clock::advance_for_tests(5);
    update_with(
        &mut resolved,
        &id,
        br#"{"status":"doing","reason":"second"}"#.as_ref(),
    )
    .unwrap();
    let since = before.status_changed_at.clone();
    assert_eq!(
        notes(&resolved, &id),
        [
            ("doing".into(), since.clone(), "first".into()),
            ("doing".into(), since, "second".into())
        ]
    );
    let show = show_with(&mut resolved, &id).unwrap();
    assert!(
        show.markdown.contains("\nreason: first") && show.markdown.contains("\nreason: second"),
        "{}",
        show.markdown
    );
}

#[test]
fn a_claim_takes_a_reason_and_records_who_gave_it() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    let (_, new, _) = resolved
        .store
        .claim_ticket(&id, "ada", Some("the blocker is a formality"))
        .unwrap();
    let note = resolved.store.status_notes(&new).unwrap().remove(0);
    assert_eq!(note.by.as_deref(), Some("ada"));
    assert_eq!(note.since, new.status_changed_at);
    // A lost claim writes no note.
    let before = snapshot(&sb);
    let err = resolved
        .store
        .claim_ticket(&id, "bob", Some("mine"))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert_eq!(snapshot(&sb), before);
    // A ticket already in doing that nobody holds: on the current entry.
    let held = new_ticket_as(&mut resolved, "Started", TicketStatus::Doing);
    let since = stored(&resolved, &held).status_changed_at;
    resolved
        .store
        .claim_ticket(&held, "ada", Some("taking over"))
        .unwrap();
    assert_eq!(
        notes(&resolved, &held),
        [("doing".into(), since, "taking over".into())]
    );
}

#[test]
fn a_refused_write_leaves_no_note() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    let before = snapshot(&sb);
    for patch in [
        // A reason is about a status.
        json!({ "reason": "why" }),
        json!({ "title": "Renamed", "reason": "why" }),
        // The text rule.
        json!({ "status": "doing", "reason": "  " }),
        json!({ "status": "doing", "reason": "a\nb" }),
        json!({ "status": "doing", "reason": "x".repeat(501) }),
        json!({ "status": "doing", "reason": null }),
        json!({ "status": "doing", "reason": 3 }),
        // A refusal of the change itself.
        json!({ "status": "done", "position": "top", "reason": "why" }),
        json!({ "status": "doing", "reason": "why", "expect_revision": "0000000000000000" }),
    ] {
        let raw = patch.to_string();
        assert!(
            update_with(&mut resolved, &id, raw.as_bytes()).is_err(),
            "{raw}"
        );
        assert_eq!(snapshot(&sb), before, "{raw}");
    }
    let err = update_with(&mut resolved, &id, br#"{"reason":"why"}"#.as_ref()).unwrap_err();
    assert!(
        err.message.starts_with("a reason needs a status"),
        "{}",
        err.message
    );
}

#[test]
fn a_ticket_without_a_recorded_history_takes_a_note() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Legacy");
    // A ticket from before TCK-0118: no history.
    rusqlite::Connection::open(sb.root().join(".ticket/ticket.db"))
        .unwrap()
        .execute("UPDATE tickets SET status_history = NULL", ())
        .unwrap();
    let since = stored(&resolved, &id).status_changed_at;
    let status = stored(&resolved, &id).status;
    let here = TicketStatus::parse(&status).unwrap();
    resolved
        .store
        .update_ticket(
            &id,
            &ticket::store::TicketPatch {
                status: Some(here),
                reason: Some("why".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let want = [(status, since, "why".to_string())];
    assert_eq!(notes(&resolved, &id), want);
    // The first recorded move seeds that entry; the note is still on it.
    ticket::clock::advance_for_tests(5);
    resolved
        .store
        .update_ticket(
            &id,
            &ticket::store::TicketPatch {
                status: Some(TicketStatus::Done),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(notes(&resolved, &id), want);
}

// --- the ticket's lifecycle ----------------------------------------------------------------

#[test]
fn notes_follow_rename_delete_restore_and_purge() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    mv(&mut resolved, &id, TicketStatus::Doing, "why");
    let line = log(&resolved, &id);
    update_with(&mut resolved, &id, br#"{"title":"Another name"}"#.as_ref()).unwrap();
    assert_eq!(
        log(&resolved, &id),
        line,
        "the log moved with the directory"
    );
    let mut no = || Ok(String::new());
    delete_with(&mut resolved, &id, false, false, false, &mut no).unwrap();
    assert!(move_reasoned_with(&mut resolved, &id, TicketStatus::Doing, None, Some("x")).is_err());
    restore_with(&mut resolved, &id).unwrap();
    assert_eq!(texts(&resolved, &id), ["why"]);
    delete_with(&mut resolved, &id, true, true, false, &mut no).unwrap();
    assert!(resolved.store.status_note_events().unwrap().is_empty());
}

// --- the history view ----------------------------------------------------------------------

#[test]
fn a_history_row_carries_its_notes() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let noted = new_ticket(&mut resolved, "Noted");
    let plain = new_ticket(&mut resolved, "Plain");
    mv(&mut resolved, &noted, TicketStatus::Doing, "why");
    let since = stored(&resolved, &noted).status_changed_at;
    move_with(&mut resolved, &noted, TicketStatus::Todo).unwrap();
    let out = history_with(&resolved, &HistoryQuery::default()).unwrap();
    let row = |id: &str| -> Value {
        out.data["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .clone()
    };
    let notes = row(&noted)["status_notes"].clone();
    assert_eq!(notes.as_array().unwrap().len(), 1);
    assert_eq!(notes[0]["status"], "doing");
    assert_eq!(notes[0]["since"], since.as_str());
    assert_eq!(notes[0]["text"], "why");
    assert!(row(&plain).get("status_notes").is_none());
}

// --- the mirror: versions, duplicates, hand edits ---------------------------------------------

#[test]
fn a_note_leaves_the_older_lines_as_they_were() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    ticket::questions::add_with(
        &mut resolved,
        &id,
        "{\"question\":\"Which way?\"}\n",
        ticket::questions::LocalFiles::Disabled,
    )
    .unwrap();
    let older = log(&resolved, &id);
    assert!(older.starts_with("{\"v\":2,"), "{older}");
    mv(&mut resolved, &id, TicketStatus::Doing, "why");
    ticket::questions::add_with(
        &mut resolved,
        &id,
        "{\"question\":\"And now?\"}\n",
        ticket::questions::LocalFiles::Disabled,
    )
    .unwrap();
    let log = log(&resolved, &id);
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(format!("{}\n", lines[0]), older, "byte-identical");
    assert!(lines[1].starts_with("{\"v\":3,") && lines[1].contains("status.note"));
    assert!(lines[2].starts_with("{\"v\":2,"), "a question is still v2");
    // Nothing for sync to do; the questions fold as before.
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    let all = resolved
        .store
        .list_questions(&id, &ticket::store::QuestionFilter::default())
        .unwrap();
    assert_eq!(all.len(), 2);
}

#[test]
fn a_note_of_a_newer_version_and_a_mangled_one_are_conflicts() {
    for (from, to, want) in [
        (
            "{\"v\":3,",
            "{\"v\":4,",
            "event format v4; this build reads v3",
        ),
        ("\"text\":\"why\"", "\"text\":\"who\"", "a mangled line"),
    ] {
        let sb = Sandbox::new();
        let mut resolved = sb.resolved();
        let id = new_ticket(&mut resolved, "Probe");
        mv(&mut resolved, &id, TicketStatus::Doing, "why");
        let path = owned_dir(&resolved, &id).join("discussion.jsonl");
        let edited = log(&resolved, &id).replacen(from, to, 1);
        std::fs::write(&path, &edited).unwrap();
        let out = sync_with(&resolved, false, false, false).unwrap();
        assert!(out.needs_attention_code(), "{}", out.markdown);
        assert!(out.markdown.contains(want), "{}", out.markdown);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited, "kept");
        assert_eq!(texts(&resolved, &id), ["why"]);
    }
}

// --- two clones -----------------------------------------------------------------------------

fn next_second() {
    ticket::clock::advance_for_tests(2);
}

fn clones() -> TwoClones {
    let c = TwoClones::builder().titles(&["Shared"]).build();
    for dir in [&c.a_path, &c.b_path] {
        let command = ticket::project::git_driver::driver_command(Path::new(common::BIN));
        git(dir, &["config", "--local", "merge.ticket.driver", &command]);
    }
    c
}

/// Merge the other clone, sync without a conflict, commit what it changed.
fn pull_and_sync(side: &ResolvedProject, root: &Path) {
    next_second();
    assert!(!pull(root), "git merges clean");
    let out = sync_with(side, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    if !git(root, &["status", "--porcelain"]).is_empty() {
        commit_all(root, "regenerate");
    }
}

#[test]
fn a_note_replays_on_another_clone_once() {
    let mut c = clones();
    let id = c.ids[0].clone();
    mv(&mut c.a, &id, TicketStatus::Doing, "why");
    commit_all(&c.a_path, "a: doing");
    pull_and_sync(&c.b, &c.b_path);
    assert_eq!(notes(&c.b, &id), notes(&c.a, &id));
    assert_eq!(texts(&c.b, &id), ["why"]);
    // The same line twice, shuffled among others, is the same set.
    let path = owned_dir(&c.b, &id).join("discussion.jsonl");
    let line = log(&c.b, &id);
    std::fs::write(&path, format!("{line}{line}")).unwrap();
    let out = sync_with(&c.b, false, false, false).unwrap();
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    assert_eq!(texts(&c.b, &id), ["why"]);
}

/// Both clones close the ticket, each with a reason; the fold of the merged
/// history keeps the earlier close, and both notes are shown on it.
#[test]
fn the_notes_of_a_folded_duplicate_close_are_shown_on_the_kept_one() {
    let mut c = clones();
    let id = c.ids[0].clone();
    mv(&mut c.a, &id, TicketStatus::Done, "a: shipped");
    let kept = stored(&c.a, &id).status_changed_at;
    commit_all(&c.a_path, "a: done");
    next_second();
    mv(&mut c.b, &id, TicketStatus::Done, "b: shipped too");
    assert_ne!(stored(&c.b, &id).status_changed_at, kept);
    commit_all(&c.b_path, "b: done");
    pull_and_sync(&c.b, &c.b_path);
    pull_and_sync(&c.a, &c.a_path);
    for side in [&c.a, &c.b] {
        assert_eq!(stored(side, &id).status_changed_at, kept);
        assert_eq!(
            notes(side, &id),
            [
                ("done".into(), kept.clone(), "a: shipped".into()),
                ("done".into(), kept.clone(), "b: shipped too".into()),
            ]
        );
    }
    assert_eq!(log(&c.a, &id), log(&c.b, &id));
    let show = show_with(&mut c.a, &id).unwrap();
    assert!(
        show.markdown.contains("reason: a: shipped")
            && show.markdown.contains("reason: b: shipped"),
        "{}",
        show.markdown
    );
}

/// A fresh clone adopts the directory, notes included.
#[test]
fn adoption_reads_the_notes() {
    let c = TwoClones::builder()
        .titles(&["Shared"])
        .seed(|a, ids| {
            mv(a, &ids[0], TicketStatus::Doing, "why");
        })
        .build();
    assert_eq!(texts(&c.b, &c.ids[0]), ["why"]);
    assert_eq!(notes(&c.a, &c.ids[0]), notes(&c.b, &c.ids[0]));
}
