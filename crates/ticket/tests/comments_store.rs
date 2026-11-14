//! Storage-layer tests for TCK-0013 (comments): the anchor validation
//! matrix (exact bounds accepted, off-by-one rejected naming the document's
//! real bounds, reversed spans, empty documents), char-vs-byte anchoring on
//! multibyte documents, extraction-over-supplied `--src-text`, the
//! **invariance pin** (comment ops never touch hashes/revision/mirror, only
//! bump `modified_at`), the lifecycle, and soft-delete refusals. Everything
//! runs through the real store paths (the seams the CLI drives), on tempdir
//! projects — no raw-SQL writes except where an invalid state is the point.

use std::fs;
use std::path::PathBuf;

use tempfile::tempdir;

use ticket::comments::{extract_anchor_text, Anchor};
use ticket::error::{ErrorKind, TicketError};
use ticket::model::{Comment, TicketStatus};
use ticket::store::{CommentFilter, ContentTarget, NewTicket, Store};

// --- helpers ---------------------------------------------------------------

fn project() -> (tempfile::TempDir, Store) {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    (tmp, store)
}

fn ticket_with_desc(store: &Store, desc: &str) -> String {
    let id = store
        .create_ticket(
            "TCK",
            NewTicket {
                title: "Comments under test".to_string(),
                status: TicketStatus::Todo,
                theme: None,
                release: None,
            },
        )
        .unwrap()
        .id;
    store.set_ticket_description(&id, desc).unwrap();
    id
}

fn anchor(line: usize, char: usize) -> Anchor {
    Anchor { line, char }
}

fn add(store: &Store, id: &str, from: Anchor, to: Anchor) -> Result<(Comment, bool), TicketError> {
    store.add_comment(id, ContentTarget::Desc, from, to, None, "a remark")
}

/// The canonical validation doc: 3 lines, line 2 empty.
const DOC: &str = "alpha beta\n\ngamma delta\n";

// --- range validation matrix ------------------------------------------------

#[test]
fn exact_bounds_are_accepted() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    // First char of the first line, end-of-line cursor on the last line
    // (line 3 has 11 chars → the cursor sits at C12; extraction is
    // [from, to), so C12 includes the last char).
    let (comment, _) = add(&store, &id, anchor(1, 1), anchor(3, 12)).unwrap();
    assert_eq!(comment.src_text, "alpha beta\n\ngamma delta");
    // The empty middle line bounds are 1..=1 (a zero-char line has the
    // end-of-line cursor as its only valid position).
    let (comment, _) = add(&store, &id, anchor(2, 1), anchor(2, 1)).unwrap();
    assert_eq!(comment.src_text, "");
    // Whole-line span, one line (10 chars → cursor C11).
    let (comment, _) = add(&store, &id, anchor(1, 1), anchor(1, 11)).unwrap();
    assert_eq!(comment.src_text, "alpha beta");
}

#[test]
fn off_by_one_line_and_char_are_rejected_naming_real_bounds() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    // Line past EOF.
    let err = add(&store, &id, anchor(4, 1), anchor(4, 1)).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("line 4 is out of range"),
        "{}",
        err.message
    );
    assert!(
        err.message
            .contains("the description has 3 lines (valid lines: 1..=3)"),
        "{}",
        err.message
    );
    // Char past the end-of-line cursor (len+1 is valid, len+2 is not).
    let err = add(&store, &id, anchor(1, 12), anchor(1, 12)).unwrap_err();
    assert!(
        err.message.contains(
            "char 12 is out of range on line 1 — that line has 10 chars \
                       (valid chars: 1..=11)"
        ),
        "{}",
        err.message
    );
    // Zero line and zero char (the L0/C0 probes).
    let err = add(&store, &id, anchor(0, 1), anchor(1, 1)).unwrap_err();
    assert!(
        err.message.contains("line 0 is out of range") && err.message.contains("1..=3"),
        "{}",
        err.message
    );
    let err = add(&store, &id, anchor(1, 0), anchor(1, 1)).unwrap_err();
    assert!(
        err.message.contains("char 0 is out of range on line 1"),
        "{}",
        err.message
    );
    // The same bounds on --to, with the flag named.
    let err = add(&store, &id, anchor(1, 1), anchor(9, 1)).unwrap_err();
    assert!(
        err.message.contains("--to L9-C1: line 9 is out of range"),
        "{}",
        err.message
    );
}

#[test]
fn reversed_spans_are_rejected() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    let err = add(&store, &id, anchor(3, 1), anchor(1, 11)).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains("the anchor end L1-C11 precedes its start L3-C1"),
        "{}",
        err.message
    );
    // Same line, reversed chars.
    let err = add(&store, &id, anchor(1, 6), anchor(1, 2)).unwrap_err();
    assert!(
        err.message
            .contains("the anchor end L1-C2 precedes its start L1-C6"),
        "{}",
        err.message
    );
    // Equal anchors are allowed (empty span).
    add(&store, &id, anchor(1, 6), anchor(1, 6)).unwrap();
}

#[test]
fn empty_documents_refuse_anchoring() {
    let (_tmp, store) = project();
    let id = store
        .create_ticket(
            "TCK",
            NewTicket {
                title: "No content".to_string(),
                status: TicketStatus::Todo,
                theme: None,
                release: None,
            },
        )
        .unwrap()
        .id;
    let err = add(&store, &id, anchor(1, 1), anchor(1, 1)).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains("the description of this ticket is empty"),
        "{}",
        err.message
    );
    // The spec target names the spec document.
    let err = store
        .add_comment(
            &id,
            ContentTarget::Spec,
            anchor(1, 1),
            anchor(1, 1),
            None,
            "x",
        )
        .unwrap_err();
    assert!(
        err.message.contains("the spec of this ticket is empty"),
        "{}",
        err.message
    );
}

#[test]
fn malformed_anchor_positions_are_rejected() {
    for raw in [
        "l3-c1", "L3", "L3-", "-C1", "LC", "L3-C1x", "L3-C1-C2", "L 3-C 1", "3-1", "",
    ] {
        let err = Anchor::parse(raw).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{raw:?}");
        assert!(
            err.message.contains("is not a line-char position"),
            "{raw}: {}",
            err.message
        );
    }
    // Absurdly large numbers parse as anchors and fail the real bounds.
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    let big = Anchor {
        line: 9_999_999_999_999_999_999,
        char: 1,
    };
    let err = add(&store, &id, big, big).unwrap_err();
    assert!(
        err.message
            .contains("line 9999999999999999999 is out of range"),
        "{}",
        err.message
    );
    assert!(Anchor::parse("L99999999999999999999999-C1").is_err());
}

// --- char-vs-byte (multibyte documents) --------------------------------------

#[test]
fn anchors_count_chars_not_bytes_on_multibyte_documents() {
    let (_tmp, store) = project();
    // Line 1: 7 CJK chars = 21 bytes; line 2: emoji + space + word.
    let doc = "日本語テキスト\n👍 done\n";
    let id = ticket_with_desc(&store, doc);
    // C bounds are chars: line 1 has 7 chars → valid 1..=8.
    let (comment, _) = add(&store, &id, anchor(1, 3), anchor(1, 5)).unwrap();
    assert_eq!(comment.src_text, "語テ", "chars 3..=4 by character");
    let (comment, _) = add(&store, &id, anchor(1, 1), anchor(1, 8)).unwrap();
    assert_eq!(
        comment.src_text, "日本語テキスト",
        "end-of-line cursor = char 8"
    );
    // Mixed line: emoji is ONE char (4 bytes).
    let (comment, _) = add(&store, &id, anchor(2, 1), anchor(2, 2)).unwrap();
    assert_eq!(comment.src_text, "👍");
    let (comment, _) = add(&store, &id, anchor(2, 1), anchor(2, 7)).unwrap();
    assert_eq!(comment.src_text, "👍 done");
    // Off-by-one in chars: char 9 on line 1 is out of range (8 is the
    // cursor), even though byte 9 exists mid-character.
    let err = add(&store, &id, anchor(1, 9), anchor(1, 9)).unwrap_err();
    assert!(
        err.message
            .contains("that line has 7 chars (valid chars: 1..=8)"),
        "{}",
        err.message
    );
    // A span across the multibyte boundary extracts by chars: C7 on line 1
    // is ト (the 7th character — its bytes start at 18), through the
    // newline, up to the emoji (one char, four bytes) on line 2.
    assert_eq!(
        extract_anchor_text(doc, anchor(1, 7), anchor(2, 2)),
        "ト\n👍"
    );
}

// --- extraction is truth (--src-text cross-check) ----------------------------

#[test]
fn src_text_hint_mismatch_warns_and_extraction_wins() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    let (comment, mismatch) = store
        .add_comment(
            &id,
            ContentTarget::Desc,
            anchor(1, 1),
            anchor(1, 6),
            Some("deliberately wrong"),
            "remark",
        )
        .unwrap();
    assert!(mismatch, "the hint disagreed with extraction");
    assert_eq!(comment.src_text, "alpha", "the extracted value is stored");
    // A matching hint is silent.
    let (comment, mismatch) = store
        .add_comment(
            &id,
            ContentTarget::Desc,
            anchor(1, 1),
            anchor(1, 6),
            Some("alpha"),
            "remark",
        )
        .unwrap();
    assert!(!mismatch);
    assert_eq!(comment.src_text, "alpha");
    // No hint: no mismatch signal.
    let (_, mismatch) = add(&store, &id, anchor(1, 1), anchor(1, 3)).unwrap();
    assert!(!mismatch);
}

#[test]
fn target_revision_pins_the_current_document_hash() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    let ticket = store.get_ticket(&id).unwrap().unwrap();
    let (comment, _) = add(&store, &id, anchor(1, 1), anchor(1, 5)).unwrap();
    assert_eq!(comment.target_revision, ticket.desc_hash);
    store
        .set_ticket_content(&id, ContentTarget::Spec, "spec body\n")
        .unwrap();
    let ticket = store.get_ticket(&id).unwrap().unwrap();
    let (comment, _) = store
        .add_comment(
            &id,
            ContentTarget::Spec,
            anchor(1, 1),
            anchor(1, 5),
            None,
            "x",
        )
        .unwrap();
    assert_eq!(comment.target_revision, ticket.spec_hash);
}

// --- the invariance pin (spec: MUST hold) -------------------------------------

/// Snapshot of everything a comment op must NOT touch: the ticket's hashed
/// identity columns, the mirror_state rows, and the task directory's file
/// listing (name, size, mtime — a write anywhere under the tree moves it).
struct InvarianceSnapshot {
    desc_hash: String,
    spec_hash: String,
    revision: String,
    mirror_rows: i64,
    task_tree: Vec<(PathBuf, u64, std::time::SystemTime)>,
}

fn snapshot(store: &Store, root: &tempfile::TempDir, id: &str) -> InvarianceSnapshot {
    let ticket = store.get_ticket(id).unwrap().unwrap();
    let mirror_rows: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM mirror_state", (), |row| row.get(0))
        .unwrap();
    let mut tree = Vec::new();
    let task_dir = root.path().join("docs").join("tasks");
    if task_dir.is_dir() {
        collect_tree(&task_dir, &mut tree);
    }
    InvarianceSnapshot {
        desc_hash: ticket.desc_hash,
        spec_hash: ticket.spec_hash,
        revision: ticket.revision,
        mirror_rows,
        task_tree: tree,
    }
}

fn collect_tree(dir: &std::path::Path, out: &mut Vec<(PathBuf, u64, std::time::SystemTime)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let meta = entry.metadata().unwrap();
        if meta.is_dir() {
            collect_tree(&entry.path(), out);
        } else {
            out.push((
                entry.path(),
                meta.len(),
                meta.modified().unwrap_or(std::time::UNIX_EPOCH),
            ));
        }
    }
}

#[test]
fn comment_ops_preserve_hashes_revision_and_mirror_and_bump_modified_at() {
    let (tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    // Grow the anchor set through every op in the ticket's lifecycle.
    let (c1, _) = add(&store, &id, anchor(1, 1), anchor(1, 5)).unwrap();

    let last_modified = store.get_ticket(&id).unwrap().unwrap().modified_at;
    let before = snapshot(&store, &tmp, &id);

    // close
    store.set_comment_status(&id, &c1.id, false).unwrap();
    // reopen
    store.set_comment_status(&id, &c1.id, true).unwrap();
    // edit
    store.edit_comment(&id, &c1.id, "edited remark").unwrap();
    // remove
    store.remove_comment(&id, &c1.id).unwrap();

    let after_ticket = store.get_ticket(&id).unwrap().unwrap();
    let after = snapshot(&store, &tmp, &id);
    assert_eq!(after.desc_hash, before.desc_hash, "desc_hash untouched");
    assert_eq!(after.spec_hash, before.spec_hash, "spec_hash untouched");
    assert_eq!(after.revision, before.revision, "revision untouched");
    assert_eq!(
        after.mirror_rows, before.mirror_rows,
        "no mirror_state rows"
    );
    assert_eq!(
        after.mirror_rows, 0,
        "a store-path project writes no mirror"
    );
    assert_eq!(after.task_tree, before.task_tree, "task_dir untouched");
    assert!(
        after_ticket.modified_at > last_modified,
        "modified_at bumps: {} -> {}",
        last_modified,
        after_ticket.modified_at
    );

    // Per-op monotonicity: each individual op strictly bumps modified_at.
    let mut prev = after_ticket.modified_at;
    let (c2, _) = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap();
    let now = store.get_ticket(&id).unwrap().unwrap().modified_at;
    assert!(now > prev, "add bumps: {prev} -> {now}");
    prev = now;
    store.set_comment_status(&id, &c2.id, false).unwrap();
    let now = store.get_ticket(&id).unwrap().unwrap().modified_at;
    assert!(now > prev, "close bumps: {prev} -> {now}");
    prev = now;
    store.set_comment_status(&id, &c2.id, true).unwrap();
    let now = store.get_ticket(&id).unwrap().unwrap().modified_at;
    assert!(now > prev, "reopen bumps: {prev} -> {now}");
    prev = now;
    store.edit_comment(&id, &c2.id, "again").unwrap();
    let now = store.get_ticket(&id).unwrap().unwrap().modified_at;
    assert!(now > prev, "edit bumps: {prev} -> {now}");
    prev = now;
    store.remove_comment(&id, &c2.id).unwrap();
    let now = store.get_ticket(&id).unwrap().unwrap().modified_at;
    assert!(now > prev, "remove bumps: {prev} -> {now}");
}

// --- lifecycle -----------------------------------------------------------------

#[test]
fn ids_are_random_hash_ids_and_never_reused() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    let a = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap().0;
    let b = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap().0;
    let c = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap().0;
    // TCK-0131: `c-` + ≥ 7 Crockford characters, never all digits.
    for comment in [&a, &b, &c] {
        assert!(
            ticket::discussion::is_hash_id(&comment.id),
            "{}",
            comment.id
        );
        assert_eq!(comment.id.len(), "c-".len() + 7);
    }
    assert!(a.id != b.id && b.id != c.id && a.id != c.id);
    // Remove the newest, add again: the id is NOT reused.
    store.remove_comment(&id, &c.id).unwrap();
    let d = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap().0;
    assert!(![&a.id, &b.id, &c.id].contains(&&d.id));
    // A failed add (validation) writes nothing — no row, no event.
    let events = store.discussion_events(&id).unwrap().len();
    assert!(add(&store, &id, anchor(9, 9), anchor(9, 9)).is_err());
    assert_eq!(store.discussion_events(&id).unwrap().len(), events);
    // Creation order, not id order.
    let e = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap().0;
    let listed: Vec<String> = store
        .list_comments(&id, &CommentFilter::default())
        .unwrap()
        .into_iter()
        .map(|comment| comment.id)
        .collect();
    assert_eq!(listed, vec![a.id, b.id, d.id, e.id]);
}

#[test]
fn close_reopen_toggle_and_idempotent_errors() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    let (c, _) = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap();
    let closed = store.set_comment_status(&id, &c.id, false).unwrap();
    assert_eq!(closed.status, "closed");
    let err = store.set_comment_status(&id, &c.id, false).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("already closed"), "{}", err.message);
    let reopened = store.set_comment_status(&id, &c.id, true).unwrap();
    assert_eq!(reopened.status, "open");
    let err = store.set_comment_status(&id, &c.id, true).unwrap_err();
    assert!(err.message.contains("already reopened"), "{}", err.message);
}

#[test]
fn edit_updates_text_and_last_touch_date() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    let (c, _) = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap();
    let edited = store.edit_comment(&id, &c.id, "new body").unwrap();
    assert_eq!(edited.text, "new body");
    assert!(edited.date > c.date, "date moves forward (last touch)");
    // Two edits in one second stay monotonic (the ticket rule).
    let again = store.edit_comment(&id, &c.id, "newer body").unwrap();
    assert!(again.date > edited.date);
}

#[test]
fn remove_is_soft_and_hides_the_comment_everywhere() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    let (c, _) = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap();
    let removed = store.remove_comment(&id, &c.id).unwrap();
    assert!(removed.deleted_at.is_some(), "tombstone set");
    // Default listing hides it; --all shows it.
    assert!(store
        .list_comments(&id, &CommentFilter::default())
        .unwrap()
        .is_empty());
    let all = store
        .list_comments(
            &id,
            &CommentFilter {
                include_deleted: true,
                ..CommentFilter::default()
            },
        )
        .unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].id, c.id);
    // The show set hides it.
    assert!(store.ticket_comments_for_show(&id).unwrap().is_empty());
    // Ops on a removed comment are NotFound (it is hidden).
    for result in [
        store.set_comment_status(&id, &c.id, false),
        store.edit_comment(&id, &c.id, "x"),
        store.remove_comment(&id, &c.id),
    ] {
        let err = result.unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotFound, "{}", err.message);
    }
}

#[test]
fn list_filters_target_status_and_deleted() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    store
        .set_ticket_content(&id, ContentTarget::Spec, "spec body\n")
        .unwrap();
    // Layout: a = desc open, b = spec closed, c = desc removed.
    let a = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap().0;
    let b = store
        .add_comment(
            &id,
            ContentTarget::Spec,
            anchor(1, 1),
            anchor(1, 5),
            None,
            "s",
        )
        .unwrap()
        .0;
    store.set_comment_status(&id, &b.id, false).unwrap();
    let c = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap().0;
    store.remove_comment(&id, &c.id).unwrap();

    let ids = |filter: &CommentFilter| {
        store
            .list_comments(&id, filter)
            .unwrap()
            .into_iter()
            .map(|comment| comment.id)
            .collect::<Vec<_>>()
    };
    let (a, b, c) = (a.id.as_str(), b.id.as_str(), c.id.as_str());
    assert_eq!(
        ids(&CommentFilter::default()),
        vec![a, b],
        "default: removed hidden, both statuses shown"
    );
    assert_eq!(
        ids(&CommentFilter {
            status: Some("open"),
            ..CommentFilter::default()
        }),
        vec![a]
    );
    assert_eq!(
        ids(&CommentFilter {
            status: Some("closed"),
            ..CommentFilter::default()
        }),
        vec![b]
    );
    assert_eq!(
        ids(&CommentFilter {
            target: Some(ContentTarget::Desc),
            ..CommentFilter::default()
        }),
        vec![a]
    );
    assert_eq!(
        ids(&CommentFilter {
            target: Some(ContentTarget::Spec),
            include_deleted: true,
            ..CommentFilter::default()
        }),
        vec![b]
    );
    assert_eq!(
        ids(&CommentFilter {
            include_deleted: true,
            ..CommentFilter::default()
        }),
        vec![a, b, c],
        "creation order, tombstone included under --all"
    );
}

// --- soft-deleted tickets -------------------------------------------------------

#[test]
fn soft_deleted_tickets_refuse_comment_ops_but_list_works() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    let (c, _) = add(&store, &id, anchor(1, 1), anchor(1, 2)).unwrap();
    store.soft_delete_ticket(&id).unwrap();

    let refusal = |result: Result<Comment, TicketError>| {
        let err = result.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{}", err.message);
        assert!(
            err.message.contains("is deleted") && err.message.contains("restore"),
            "restore hint: {}",
            err.message
        );
    };
    refusal(add(&store, &id, anchor(1, 1), anchor(1, 2)).map(|(c, _)| c));
    refusal(store.set_comment_status(&id, &c.id, false));
    refusal(store.set_comment_status(&id, &c.id, true));
    refusal(store.edit_comment(&id, &c.id, "x"));
    refusal(store.remove_comment(&id, &c.id));
    // list still works on the tombstoned ticket.
    let listed = store.list_comments(&id, &CommentFilter::default()).unwrap();
    assert_eq!(listed.len(), 1);
}

#[test]
fn unknown_comment_or_ticket_is_not_found() {
    let (_tmp, store) = project();
    let id = ticket_with_desc(&store, DOC);
    let err = store
        .set_comment_status(&id, "c-999999", false)
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        err.message
            .contains(&format!("comment c-999999 not found on ticket {id}")),
        "{}",
        err.message
    );
    // A comment of ANOTHER ticket is not reachable through this one.
    let other = store
        .create_ticket(
            "TCK",
            NewTicket {
                title: "Other".to_string(),
                status: TicketStatus::Todo,
                theme: None,
                release: None,
            },
        )
        .unwrap()
        .id;
    store.set_ticket_description(&other, DOC).unwrap();
    let (c, _) = add(&store, &other, anchor(1, 1), anchor(1, 2)).unwrap();
    let err = store.set_comment_status(&id, &c.id, false).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}
