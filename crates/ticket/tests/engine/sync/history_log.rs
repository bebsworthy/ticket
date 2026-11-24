//! TCK-0130: the status history in a union-merged `history.log`.
//!
//! - two real git clones moving the SAME ticket concurrently: with the
//!   committed `.gitattributes` (`merge=union`, written by `ticket init`)
//!   the log merges without a git conflict; `ticket.md`'s status group
//!   still conflicts in git, and once the human picks the side that
//!   matches the log's latest entry `ticket sync` imports the union (exit
//!   0); picking the other side is a ticket conflict until the log gets
//!   the missing entry;
//! - two clones moving DIFFERENT tickets merge clean, end to end;
//! - TCK-j36d: a pulled close (done, canceled, a done→canceled refresh)
//!   keeps the mover's `closed:` stamp — equal revisions, identical
//!   `ticket.md` bytes, a clean tree; both clones closing one ticket
//!   converge on one stamp;
//! - TCK-vw7y: they converge without a conflict, whichever clone merges,
//!   and when the ticket reopens before or after the fold; a removed or
//!   rewritten line still diverges;
//! - a merge WITHOUT the attribute leaves conflict markers in the log —
//!   the fold skips them and imports the union;
//! - the catch-up: a clean `ticket.md` still carrying a `history:` block
//!   (an upgraded checkout) is rewritten once by `ticket sync` into
//!   `ticket.md` without the block + `history.log` — quietly (no import,
//!   no conflict) and without moving `modified_at`;
//! - `--keep-file` / `--keep-db` accept `<ID>:history.log`.

use crate::common;
use common::{commit_all, git, new_ticket, owned_dir, pull, Sandbox, TwoClones};

use std::path::{Path, PathBuf};

use ticket::clock::now_utc;
use ticket::hashes::file_hash;
use ticket::model::{StatusEntry, TicketStatus};
use ticket::project::resolution::ResolvedProject;
use ticket::sync::{audit_with, sync_full, sync_with};
use ticket::task::move_with;

// --- harness -----------------------------------------------------------------------

fn tokens(resolved: &ResolvedProject, id: &str) -> Vec<String> {
    resolved
        .store
        .get_ticket(id)
        .unwrap()
        .unwrap()
        .status_history
        .iter()
        .map(StatusEntry::token)
        .collect()
}

fn statuses(resolved: &ResolvedProject, id: &str) -> Vec<String> {
    resolved
        .store
        .get_ticket(id)
        .unwrap()
        .unwrap()
        .status_history
        .into_iter()
        .map(|entry| entry.status)
        .collect()
}

/// Distinct second-precision stamps for the two sides' moves (two
/// seconds: a write right after another can be stamped one second ahead
/// — `modified_at` is strictly monotonic).
///
/// TCK-9zgt: the in-process test clock moves instead of the wall clock
/// (both clones run on this test's thread).
fn next_second() {
    ticket::clock::advance_for_tests(2);
}

// --- two clones, real git ------------------------------------------------------------

#[test]
fn moves_of_different_tickets_merge_clean_end_to_end() {
    let mut c = TwoClones::builder()
        .titles(&["First", "Second"])
        .attributes(true)
        .build();
    let (x, y) = (c.ids[0].clone(), c.ids[1].clone());
    move_with(&mut c.a, &x, TicketStatus::Doing).expect("a moves x");
    commit_all(&c.a_path, "a: x doing");
    move_with(&mut c.b, &y, TicketStatus::Done).expect("b moves y");
    commit_all(&c.b_path, "b: y done");
    assert!(!pull(&c.b_path), "different tickets never conflict");
    let out = sync_with(&c.b, false, false, false).expect("import");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&c.b, &x), ["todo", "doing"]);
    assert_eq!(statuses(&c.b, &y), ["todo", "done"]);
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
    c.assert_fts_consistent();
}

#[test]
fn concurrent_moves_of_one_ticket_union_merge_the_log() {
    let mut c = TwoClones::builder()
        .titles(&["Shared"])
        .attributes(true)
        .build();
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Doing).expect("a moves");
    commit_all(&c.a_path, "a: doing");
    next_second();
    // TCK-j36d: a close — the pulled side stamps `closed:` with the move's
    // time, not the import's.
    move_with(&mut c.b, &id, TicketStatus::Done).expect("b moves");
    commit_all(&c.b_path, "b: done");
    let a_tokens = tokens(&c.a, &id);
    let b_tokens = tokens(&c.b, &id);

    // B merges A: ticket.md's status group conflicts in git; the log
    // never does (merge=union).
    assert!(pull(&c.b_path), "the status lines conflict in ticket.md");
    let rel_dir = owned_dir(&c.b, &id)
        .file_name()
        .map(|name| format!("docs/tasks/{}", name.to_string_lossy()))
        .unwrap();
    let unmerged = git(&c.b_path, &["diff", "--name-only", "--diff-filter=U"]);
    assert_eq!(
        unmerged.trim(),
        format!("{rel_dir}/ticket.md"),
        "{unmerged}"
    );
    let log = std::fs::read_to_string(c.b_path.join(&rel_dir).join("history.log")).unwrap();
    assert!(!log.contains("<<<<<<<"), "{log}");
    for token in a_tokens.iter().chain(&b_tokens) {
        assert!(log.contains(token.as_str()), "{token} in {log}");
    }

    // The human keeps B's side (done — the latest entry): imports clean.
    git(
        &c.b_path,
        &["checkout", "--ours", &format!("{rel_dir}/ticket.md")],
    );
    commit_all(&c.b_path, "merge");
    let out = sync_with(&c.b, false, false, false).expect("import");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&c.b, &id), ["todo", "doing", "done"]);
    let ticket = c.b.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.status, "done");
    let last = ticket.status_history.last().unwrap().at.clone();
    assert_eq!(ticket.status_changed_at, last);
    assert_eq!(ticket.closed_at.as_deref(), Some(last.as_str()));
    assert_eq!(
        git(&c.b_path, &["status", "--porcelain"]),
        format!(" M {rel_dir}/history.log\n"),
        "the regeneration lands the folded (sorted) log"
    );
    commit_all(&c.b_path, "b: fold");

    // A takes the merge (fast-forward) and converges on the same history
    // — and on B's close stamp, though it imports a second later.
    next_second();
    assert!(!pull(&c.a_path));
    let out = sync_with(&c.a, false, false, false).expect("a imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(tokens(&c.a, &id), tokens(&c.b, &id));
    let a_ticket = c.a.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(a_ticket.status, "done");
    assert_eq!(a_ticket.closed_at.as_deref(), Some(last.as_str()));
    assert_eq!(a_ticket.status_changed_at, last);
    assert_eq!(a_ticket.revision, ticket.revision);
    assert_eq!(git(&c.a_path, &["status", "--porcelain"]), "");
    c.assert_fts_consistent();
}

/// The pulled side of a close (TCK-j36d): B fast-forwards onto A's commit
/// and syncs; both clones then hold the same `closed_at` and revision, the
/// same `ticket.md` bytes, and B's tree stays clean.
fn assert_pulled_side_agrees(c: &TwoClones, id: &str) {
    // Import time is strictly later than the move: a regression to
    // stamping now() cannot pass by landing in the same second.
    next_second();
    assert!(!pull(&c.b_path), "a fast-forward");
    let out = sync_with(&c.b, false, false, false).expect("b imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let a_ticket = c.a.store.get_ticket(id).unwrap().unwrap();
    let b_ticket = c.b.store.get_ticket(id).unwrap().unwrap();
    assert_eq!(b_ticket.status, a_ticket.status);
    assert!(a_ticket.closed_at.is_some());
    assert_eq!(b_ticket.closed_at, a_ticket.closed_at);
    assert_eq!(
        b_ticket.closed_at.as_deref(),
        Some(b_ticket.status_changed_at.as_str())
    );
    assert_eq!(b_ticket.revision, a_ticket.revision);
    let a_md = std::fs::read(owned_dir(&c.a, id).join("ticket.md")).unwrap();
    let b_md = std::fs::read(owned_dir(&c.b, id).join("ticket.md")).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&b_md),
        String::from_utf8_lossy(&a_md)
    );
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
}

#[test]
fn pulled_close_keeps_the_movers_closed_stamp() {
    let mut c = TwoClones::builder()
        .titles(&["Closing"])
        .attributes(true)
        .build();
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Done).expect("a closes");
    commit_all(&c.a_path, "a: done");
    assert_pulled_side_agrees(&c, &id);
    c.assert_fts_consistent();
}

#[test]
fn pulled_cancel_keeps_the_movers_closed_stamp() {
    let mut c = TwoClones::builder()
        .titles(&["Canceling"])
        .attributes(true)
        .build();
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Canceled).expect("a cancels");
    commit_all(&c.a_path, "a: canceled");
    assert_pulled_side_agrees(&c, &id);
    c.assert_fts_consistent();
}

#[test]
fn pulled_closed_to_closed_move_refreshes_to_the_movers_stamp() {
    let mut c = TwoClones::builder()
        .titles(&["Refreshing"])
        .attributes(true)
        .build();
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Done).expect("a closes");
    commit_all(&c.a_path, "a: done");
    assert_pulled_side_agrees(&c, &id);
    let first = c.b.store.get_ticket(&id).unwrap().unwrap().closed_at;
    next_second();
    move_with(&mut c.a, &id, TicketStatus::Canceled).expect("a cancels");
    commit_all(&c.a_path, "a: canceled");
    assert_pulled_side_agrees(&c, &id);
    let second = c.b.store.get_ticket(&id).unwrap().unwrap().closed_at;
    assert_ne!(second, first, "closed→closed refreshes the stamp");
    c.assert_fts_consistent();
}

/// Register the field-level `ticket.md` merge driver (TCK-0135) in `dir`
/// with the built binary — the in-process `init_with` skips it.
fn register_driver(dir: &Path) {
    let command = ticket::project::git_driver::driver_command(Path::new(common::BIN));
    git(
        dir,
        &[
            "config",
            "--local",
            "merge.ticket.name",
            ticket::project::git_driver::DRIVER_NAME,
        ],
    );
    git(dir, &["config", "--local", "merge.ticket.driver", &command]);
}

/// Two clones with the merge driver registered, one ticket.
fn driven_clones() -> TwoClones {
    let c = TwoClones::builder()
        .titles(&["Both close", "Unrelated"])
        .attributes(true)
        .build();
    register_driver(&c.a_path);
    register_driver(&c.b_path);
    c
}

/// Move the ticket in one clone (each move in its own second) and commit.
fn move_and_commit(side: &mut ResolvedProject, root: &Path, id: &str, status: TicketStatus) {
    next_second();
    move_with(side, id, status).expect("move");
    commit_all(root, "move");
}

/// Merge the other clone (no git conflict), sync without a ticket conflict
/// and commit what the regeneration changed.
fn pull_and_sync(side: &ResolvedProject, root: &Path) {
    next_second();
    assert!(!pull(root), "git merges clean");
    let out = sync_with(side, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    if !git(root, &["status", "--porcelain"]).is_empty() {
        commit_all(root, "regenerate");
    }
}

/// Both clones hold `history` (statuses), the same stamps, revision and
/// tree, and a further sync changes nothing.
fn assert_converged(c: &TwoClones, id: &str, history: &[&str]) {
    assert_eq!(statuses(&c.a, id), history);
    assert_eq!(tokens(&c.a, id), tokens(&c.b, id));
    let a = c.a.store.get_ticket(id).unwrap().unwrap();
    let b = c.b.store.get_ticket(id).unwrap().unwrap();
    let last = a.status_history.last().unwrap().at.clone();
    assert_eq!(a.status, *history.last().unwrap());
    assert_eq!(b.status, a.status);
    assert_eq!(a.status_changed_at, last);
    assert_eq!(b.status_changed_at, last);
    assert_eq!(a.closed_at, b.closed_at);
    assert_eq!(a.closed_at.is_some(), a.status != "todo");
    assert_eq!(a.revision, b.revision);
    for (side, root) in [(&c.a, &c.a_path), (&c.b, &c.b_path)] {
        let out = sync_with(side, false, false, false).expect("sync");
        assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
        assert_eq!(out.data["imports"], serde_json::json!([]), "settled");
        assert_eq!(git(root, &["status", "--porcelain"]), "");
    }
    c.assert_fts_consistent();
}

#[test]
fn the_later_closer_pulls_the_fold_of_the_earlier_one() {
    for status in [TicketStatus::Done, TicketStatus::Canceled] {
        let mut c = driven_clones();
        let id = c.ids[0].clone();
        move_and_commit(&mut c.a, &c.a_path, &id, status);
        move_and_commit(&mut c.b, &c.b_path, &id, status);
        let mine = tokens(&c.b, &id);
        // A merges B and keeps its own (earlier) entry; B then pulls a log
        // its own entry is gone from.
        pull_and_sync(&c.a, &c.a_path);
        let log = std::fs::read_to_string(owned_dir(&c.a, &id).join("history.log")).unwrap();
        assert!(!log.contains(&mine[1]), "folded: {log}");
        // The read-only audit agrees: pending, never diverged.
        next_second();
        assert!(!pull(&c.b_path));
        let audit = audit_with(&c.b, false).expect("audit");
        assert!(!audit.markdown.contains("diverged"), "{}", audit.markdown);
        pull_and_sync(&c.b, &c.b_path);
        assert_converged(&c, &id, &["todo", status.as_str()]);
    }
}

#[test]
fn a_pulled_fold_imports_on_the_next_mutation() {
    let mut c = driven_clones();
    let (id, other) = (c.ids[0].clone(), c.ids[1].clone());
    move_and_commit(&mut c.a, &c.a_path, &id, TicketStatus::Done);
    move_and_commit(&mut c.b, &c.b_path, &id, TicketStatus::Done);
    pull_and_sync(&c.a, &c.a_path);
    assert!(!pull(&c.b_path));
    common::mtime::forward(&c.b_path.join("docs/tasks"));
    let out = move_with(&mut c.b, &other, TicketStatus::Doing).expect("an unrelated move");
    assert!(!out.needs_attention_code(), "{:?}", out.warnings);
    assert_eq!(tokens(&c.b, &id), tokens(&c.a, &id));
}

#[test]
fn a_fold_converges_when_the_ticket_reopens_around_it() {
    use TicketStatus::{Done, Todo};
    // After the fold, in the clone that merged: B pulls the fold and the
    // later moves in one go.
    let mut c = driven_clones();
    let id = c.ids[0].clone();
    move_and_commit(&mut c.a, &c.a_path, &id, Done);
    move_and_commit(&mut c.b, &c.b_path, &id, Done);
    pull_and_sync(&c.a, &c.a_path);
    move_and_commit(&mut c.a, &c.a_path, &id, Todo);
    move_and_commit(&mut c.a, &c.a_path, &id, Done);
    pull_and_sync(&c.b, &c.b_path);
    assert_converged(&c, &id, &["todo", "done", "todo", "done"]);

    // Before the fold, in the clone whose close is folded away — merged by
    // that clone, then by the other.
    for b_merges in [true, false] {
        let mut c = driven_clones();
        let id = c.ids[0].clone();
        move_and_commit(&mut c.a, &c.a_path, &id, Done);
        move_and_commit(&mut c.b, &c.b_path, &id, Done);
        move_and_commit(&mut c.b, &c.b_path, &id, Todo);
        move_and_commit(&mut c.b, &c.b_path, &id, Done);
        if b_merges {
            // The driver keeps the earlier of the two `done` stamps, the
            // history the latest entry's: the history wins.
            pull_and_sync(&c.b, &c.b_path);
            pull_and_sync(&c.a, &c.a_path);
        } else {
            pull_and_sync(&c.a, &c.a_path);
            pull_and_sync(&c.b, &c.b_path);
        }
        assert_converged(&c, &id, &["todo", "done", "todo", "done"]);
    }

    // Closed, reopened and closed again in A while B closes in between:
    // B's close is the earlier of the last two, A's last one folds away.
    for b_merges in [true, false] {
        let mut c = driven_clones();
        let id = c.ids[0].clone();
        move_and_commit(&mut c.a, &c.a_path, &id, Done);
        move_and_commit(&mut c.a, &c.a_path, &id, Todo);
        move_and_commit(&mut c.b, &c.b_path, &id, Done);
        let kept = tokens(&c.b, &id)[1].clone();
        move_and_commit(&mut c.a, &c.a_path, &id, Done);
        if b_merges {
            pull_and_sync(&c.b, &c.b_path);
            pull_and_sync(&c.a, &c.a_path);
        } else {
            pull_and_sync(&c.a, &c.a_path);
            pull_and_sync(&c.b, &c.b_path);
        }
        assert_converged(&c, &id, &["todo", "done", "todo", "done"]);
        assert_eq!(tokens(&c.b, &id)[3], kept);
    }
}

/// The same bytes as a pulled fold, but written by hand: a removed or
/// rewritten line stays a conflict — right after the close was committed,
/// and after a pull was reconciled.
#[test]
fn a_hand_rewritten_line_still_diverges() {
    let mut c = driven_clones();
    let (id, other) = (c.ids[0].clone(), c.ids[1].clone());
    move_and_commit(&mut c.a, &c.a_path, &other, TicketStatus::Doing);
    pull_and_sync(&c.b, &c.b_path);
    let dir = owned_dir(&c.b, &id);
    next_second();
    let before_close = now_utc();
    move_and_commit(&mut c.b, &c.b_path, &id, TicketStatus::Done);
    let mine = tokens(&c.b, &id);
    let log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    let edits = [
        log.replace(&mine[1], &format!("done@{before_close}")),
        log.replace(&mine[1], "done@2099-01-01T00:00:00Z"),
        log.replace(&mine[1], &format!("canceled@{before_close}")),
    ];
    for edit in edits {
        assert_ne!(edit, log);
        std::fs::write(dir.join("history.log"), &edit).unwrap();
        let out = sync_with(&c.b, false, false, false).expect("sync");
        assert!(
            out.markdown.contains("history diverged"),
            "{edit}: {}",
            out.markdown
        );
        assert_eq!(tokens(&c.b, &id), mine, "nothing applied");
    }
    // A plain removal is a regression, as before.
    std::fs::write(dir.join("history.log"), format!("{}\n", mine[0])).unwrap();
    let out = sync_with(&c.b, false, false, false).expect("sync");
    assert!(out.markdown.contains("regressed:"), "{}", out.markdown);
    assert_eq!(tokens(&c.b, &id), mine, "nothing applied");
}

#[test]
fn both_clones_closing_one_ticket_converge_on_one_closed_stamp() {
    let mut c = driven_clones();
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Done).expect("a closes");
    commit_all(&c.a_path, "a: done");
    next_second();
    move_with(&mut c.b, &id, TicketStatus::Done).expect("b closes");
    commit_all(&c.b_path, "b: done");

    // The driver merges the same status (the earlier stamp, A's); the log
    // unions and its fold collapses the repeated `done`, keeping the
    // earliest. B's own `done` entry is folded away, not lost: it imports.
    assert!(!pull(&c.b_path), "the driver merges a same-status move");
    let rel_dir = owned_dir(&c.b, &id)
        .file_name()
        .map(|name| format!("docs/tasks/{}", name.to_string_lossy()))
        .unwrap();
    let merged = std::fs::read_to_string(c.b_path.join(&rel_dir).join("ticket.md")).unwrap();
    let a_ticket = c.a.store.get_ticket(&id).unwrap().unwrap();
    let a_stamp = a_ticket.status_changed_at;
    assert!(
        merged.contains(&format!("status_changed: {a_stamp}\n")),
        "the driver keeps the earlier stamp: {merged}"
    );
    let out = sync_with(&c.b, false, false, false).expect("b imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    let b_ticket = c.b.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(b_ticket.status_changed_at, a_stamp);
    assert_eq!(b_ticket.closed_at.as_deref(), Some(a_stamp.as_str()));
    if !git(&c.b_path, &["status", "--porcelain"]).is_empty() {
        commit_all(&c.b_path, "b: regenerate");
    }
    assert!(!pull(&c.a_path), "a fast-forwards onto the merge");
    let out = sync_with(&c.a, false, false, false).expect("a imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);

    let a_ticket = c.a.store.get_ticket(&id).unwrap().unwrap();
    let b_ticket = c.b.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(a_ticket.status, "done");
    assert_eq!(b_ticket.status, "done");
    assert!(a_ticket.closed_at.is_some());
    assert_eq!(a_ticket.closed_at, b_ticket.closed_at);
    assert_eq!(
        a_ticket.closed_at.as_deref(),
        Some(a_ticket.status_changed_at.as_str())
    );
    assert_eq!(a_ticket.status_changed_at, b_ticket.status_changed_at);
    assert_eq!(a_ticket.revision, b_ticket.revision);
    assert_eq!(tokens(&c.a, &id), tokens(&c.b, &id));
    assert_eq!(git(&c.a_path, &["status", "--porcelain"]), "");
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
    c.assert_fts_consistent();
}

#[test]
fn picking_the_older_status_is_a_conflict_until_the_log_agrees() {
    let mut c = TwoClones::builder()
        .titles(&["Shared"])
        .attributes(true)
        .build();
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Doing).expect("a moves");
    commit_all(&c.a_path, "a: doing");
    next_second();
    move_with(&mut c.b, &id, TicketStatus::Done).expect("b moves");
    commit_all(&c.b_path, "b: done");
    assert!(pull(&c.b_path));
    let dir = owned_dir(&c.b, &id);
    let rel_dir = dir
        .file_name()
        .map(|name| format!("docs/tasks/{}", name.to_string_lossy()))
        .unwrap();
    // The human keeps A's side (doing) — but done@… is the log's latest.
    git(
        &c.b_path,
        &["checkout", "--theirs", &format!("{rel_dir}/ticket.md")],
    );
    commit_all(&c.b_path, "merge");
    let before = tokens(&c.b, &id);
    let out = sync_with(&c.b, false, false, false).expect("sync");
    let records = out.data["conflicts"].as_array().unwrap();
    assert_eq!(
        records.len(),
        2,
        "ticket.md + history.log: {}",
        out.markdown
    );
    assert!(
        out.markdown.contains("does not match status: doing"),
        "{}",
        out.markdown
    );
    assert_eq!(tokens(&c.b, &id), before, "nothing applied");
    assert_eq!(c.b.store.get_ticket(&id).unwrap().unwrap().status, "done");

    // The hint's second fix: append the status ticket.md names.
    let mut log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    log.push_str(&format!("doing@{}\n", now_utc()));
    std::fs::write(dir.join("history.log"), log).unwrap();
    let out = sync_with(&c.b, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&c.b, &id), ["todo", "doing", "done", "doing"]);
    assert_eq!(c.b.store.get_ticket(&id).unwrap().unwrap().status, "doing");
    c.assert_fts_consistent();
}

#[test]
fn a_merge_without_the_attribute_leaves_markers_the_fold_skips() {
    let mut c = TwoClones::builder()
        .titles(&["Shared"])
        .attributes(false)
        .build();
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Doing).expect("a moves");
    commit_all(&c.a_path, "a: doing");
    next_second();
    move_with(&mut c.b, &id, TicketStatus::Done).expect("b moves");
    commit_all(&c.b_path, "b: done");
    assert!(pull(&c.b_path));
    let dir = owned_dir(&c.b, &id);
    let rel_dir = dir
        .file_name()
        .map(|name| format!("docs/tasks/{}", name.to_string_lossy()))
        .unwrap();
    let log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    assert!(log.contains("<<<<<<<"), "plain merge conflicts: {log}");
    // The human resolves ticket.md and commits the log as git left it.
    git(
        &c.b_path,
        &["checkout", "--ours", &format!("{rel_dir}/ticket.md")],
    );
    commit_all(&c.b_path, "merge");
    let out = sync_with(&c.b, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&c.b, &id), ["todo", "doing", "done"]);
    let log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    assert!(!log.contains("<<<<<<<"), "regenerated: {log}");
    c.assert_fts_consistent();
}

// --- the catch-up of old `history:` frontmatter ----------------------------------------

/// The pre-TCK-0130 render: the current one plus the `history:` block
/// after `status_changed:` — and NO `history.log` (an old binary never
/// wrote one). Recorded as generated, exactly what an upgrade finds.
fn plant_history_block(resolved: &ResolvedProject, id: &str) -> String {
    let ticket = resolved.store.get_ticket(id).unwrap().unwrap();
    let dir = owned_dir(resolved, id);
    let current = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    let mut block = String::from("history:\n");
    for entry in &ticket.status_history {
        block.push_str(&format!("- {}\n", entry.token()));
    }
    let stamp = format!("status_changed: {}\n", ticket.status_changed_at);
    let old = current.replacen(&stamp, &format!("{stamp}{block}"), 1);
    assert_ne!(old, current);
    std::fs::write(dir.join("ticket.md"), &old).unwrap();
    std::fs::remove_file(dir.join("history.log")).unwrap();
    let rel_dir = format!("docs/tasks/{}", dir.file_name().unwrap().to_string_lossy());
    resolved
        .store
        .mirror_delete_path(&format!("{rel_dir}/history.log"))
        .unwrap();
    resolved
        .store
        .mirror_record(
            &format!("{rel_dir}/ticket.md"),
            &file_hash(old.as_bytes()),
            &now_utc(),
            &ticket.revision,
        )
        .unwrap();
    old
}

#[test]
fn a_clean_history_block_is_caught_up_into_the_log_once_and_quietly() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Upgraded");
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let before = resolved.store.get_ticket(&id).unwrap().unwrap();
    plant_history_block(&resolved, &id);

    // Read-only audit: clean (recorded bytes), outdated, nothing missing.
    let audit = audit_with(&resolved, false).expect("audit");
    assert_eq!(audit.data["counts"]["conflicts"], 0, "{}", audit.markdown);
    assert_eq!(audit.data["counts"]["missing"], 0, "{}", audit.markdown);
    assert_eq!(audit.data["outdated"], 1, "{}", audit.markdown);

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["reformatted"], 1, "{}", out.markdown);
    assert_eq!(out.data["imports"], serde_json::json!([]), "quiet");
    let after = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(after.modified_at, before.modified_at, "modified_at kept");
    assert_eq!(after.revision, before.revision);
    let dir = owned_dir(&resolved, &id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(!text.contains("history:"), "{text}");
    assert_eq!(
        std::fs::read_to_string(dir.join("history.log")).unwrap(),
        format!(
            "todo@{}\ndoing@{}\n",
            before.status_history[0].at, before.status_history[1].at
        )
    );
    // Once.
    let again = sync_with(&resolved, false, false, false).expect("sync");
    assert!(
        again.data.get("reformatted").is_none(),
        "{}",
        again.markdown
    );
    assert!(again.data.get("outdated").is_none(), "{}", again.markdown);
    sb.assert_fts_consistent();
}

#[test]
fn a_hand_edited_history_block_still_imports_and_moves_to_the_log() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Upgraded edit");
    let old = plant_history_block(&resolved, &id);
    // The human backdates a move in the old block (a hand edit: drifted).
    let created = resolved
        .store
        .get_ticket(&id)
        .unwrap()
        .unwrap()
        .status_history[0]
        .at
        .clone();
    let edited = old.replace(
        &format!("history:\n- todo@{created}\n"),
        &format!("history:\n- backlog@2026-01-01T00:00:00Z\n- todo@{created}\n"),
    );
    assert_ne!(edited, old);
    let dir = owned_dir(&resolved, &id);
    std::fs::write(dir.join("ticket.md"), edited).unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&resolved, &id), ["backlog", "todo"]);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(!text.contains("history:"), "{text}");
    assert!(std::fs::read_to_string(dir.join("history.log"))
        .unwrap()
        .starts_with("backlog@2026-01-01T00:00:00Z\n"));
    sb.assert_fts_consistent();
}

// --- resolution -------------------------------------------------------------------------

/// A both-sides conflict on the log: the database moved (a direct write
/// outside the import pass — the `conflicted()` precedent) and the log
/// was hand-edited.
fn conflicted_log(resolved: &mut ResolvedProject, id: &str) -> PathBuf {
    let dir = owned_dir(resolved, id);
    let created = resolved
        .store
        .get_ticket(id)
        .unwrap()
        .unwrap()
        .status_history[0]
        .at
        .clone();
    std::fs::write(
        dir.join("history.log"),
        format!("backlog@2026-01-01T00:00:00Z\ntodo@{created}\n"),
    )
    .unwrap();
    resolved
        .store
        .update_ticket(
            id,
            &ticket::store::TicketPatch {
                title: Some("Moved underneath".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let out = sync_with(resolved, false, false, false).expect("sync");
    let records = out.data["conflicts"].as_array().unwrap();
    assert_eq!(records.len(), 1, "{}", out.markdown);
    assert!(
        records[0]["path"]
            .as_str()
            .unwrap()
            .ends_with("/history.log"),
        "{}",
        out.markdown
    );
    owned_dir(resolved, id)
}

#[test]
fn keep_file_on_the_log_imports_it() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Keep file");
    conflicted_log(&mut resolved, &id);
    let spec = format!("{id}:history.log");
    let out = sync_full(&resolved, Some(&spec), None, false, false, false, false).expect("keep");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&resolved, &id), ["backlog", "todo"]);
    let again = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(again.data["counts"]["conflicts"], 0, "{}", again.markdown);
    sb.assert_fts_consistent();
}

#[test]
fn keep_db_on_the_log_archives_and_regenerates_it() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Keep db");
    let before = tokens(&resolved, &id);
    let dir = conflicted_log(&mut resolved, &id);
    let spec = format!("{id}:history.log");
    let out = sync_full(&resolved, None, Some(&spec), false, false, false, false).expect("keep");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(tokens(&resolved, &id), before);
    let log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    assert_eq!(log, format!("{}\n", before.join("\n")));
    let archived = std::fs::read_dir(sb.root().join(".ticket/lost+found"))
        .unwrap()
        .count();
    assert_eq!(archived, 1);
    sb.assert_fts_consistent();
}

#[test]
fn a_deleted_log_is_a_conflict_and_keep_db_restores_it() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Deleted log");
    let dir = owned_dir(&resolved, &id);
    let log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    std::fs::remove_file(dir.join("history.log")).unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert!(out.markdown.contains("deleted while"), "{}", out.markdown);
    let spec = format!("{id}:history.log");
    let out = sync_full(&resolved, None, Some(&spec), false, false, false, false).expect("keep");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(
        std::fs::read_to_string(dir.join("history.log")).unwrap(),
        log
    );
    sb.assert_fts_consistent();
}
