//! TCK-0014 tests, part 1 — the **pure re-anchoring engine**
//! (`comments::reanchor`, no I/O) and the store integration. The engine
//! matrix follows the spec's test list: insert-before (shift, not drifted),
//! insert-inside-span (exact splits → fuzzy or drift), delete-span,
//! rename-word-inside-span (fuzzy catches mild, drift on heavy),
//! duplicate-text determinism (nearest, ties → lower), reappearing text
//! un-drifts, the prefix-append fast path vs the slow path, and idempotence
//! on an unchanged document. Store tests pin the transactional integration:
//! atomicity (poisoned comment updates roll the doc row back), the
//! drifted-column ↔ read-time-hash coherence after every write, positions
//! as hints, and `src_text` preservation. Binary flows live in
//! `reanchor_cli.rs`.

use tempfile::tempdir;

use ticket::comments::{is_drifted, reanchor, reanchor_slow_path, ReanchorOutcome, ReanchorReport};
use ticket::hashes::doc_hash;
use ticket::model::{Comment, TicketStatus};
use ticket::store::{CommentFilter, ContentTarget, NewTicket, Store};

// --- helpers ---------------------------------------------------------------

/// A minimal comment for the pure engine (everything but the anchor fields
/// is inert input).
fn comment(id: &str, from_lc: &str, to_lc: &str, src: &str) -> Comment {
    Comment {
        id: id.to_string(),
        ticket: "TCK-0001".to_string(),
        date: "2026-08-25T00:00:00Z".to_string(),
        target: "desc".to_string(),
        target_revision: "0123456789abcdef".to_string(),
        from_lc: from_lc.to_string(),
        to_lc: to_lc.to_string(),
        src_text: src.to_string(),
        text: "a remark".to_string(),
        status: "open".to_string(),
        drifted: false,
        deleted_at: None,
        actor: None,
    }
}

/// Run the engine over one comment and return `(report, its outcome)`.
fn run_one(old: &str, new: &str, c: Comment) -> (ReanchorReport, ReanchorOutcome) {
    let report = reanchor(old, new, std::slice::from_ref(&c));
    let outcome = report
        .outcomes
        .iter()
        .find(|outcome| outcome.comment_id == c.id)
        .cloned()
        .expect("one outcome per comment");
    (report, outcome)
}

fn project() -> (tempfile::TempDir, Store) {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    (tmp, store)
}

fn new_ticket(store: &Store) -> String {
    store
        .create_ticket(
            "TCK",
            NewTicket {
                title: "Re-anchoring under test".to_string(),
                status: TicketStatus::Todo,
                theme: None,
                release: None,
            },
        )
        .unwrap()
        .id
}

/// After every write: the persisted `drifted` column and the read-time hash
/// comparison (`is_drifted`) must AGREE for every visible comment on the
/// ticket (the TCK-0013 read path renders from the hash; the column is what
/// re-anchoring persisted).
fn assert_column_matches_read_time(store: &Store, id: &str) {
    let ticket = store.get_ticket(id).unwrap().unwrap();
    for c in store.list_comments(id, &CommentFilter::default()).unwrap() {
        assert_eq!(
            c.drifted,
            is_drifted(&c, &ticket),
            "column vs read-time disagree on {} ({})",
            c.id,
            c.target
        );
    }
}

// --- engine: insert / delete / rename --------------------------------------

/// Text inserted BEFORE an anchored span: the exact match shifts with it —
/// same `src_text`, moved range, not drifted (the acceptance case).
#[test]
fn insert_before_shifts_the_anchor_without_drift() {
    let old = "alpha beta\ngamma delta\n";
    let new = "NEW TOP\nalpha beta\ngamma delta\n";
    let (report, outcome) = run_one(old, new, comment("c-000001", "L1-C1", "L1-C6", "alpha"));
    assert_eq!((report.considered, report.fuzzy, report.drifted), (1, 0, 0));
    assert!(!outcome.drifted && !outcome.fuzzy);
    assert_eq!(outcome.from_lc, "L2-C1");
    assert_eq!(outcome.to_lc, "L2-C6");
    assert_eq!(outcome.target_revision, doc_hash(new));
}

/// Text inserted INSIDE the span splits the exact match; the fixed-length
/// fuzzy windows cannot absorb a whole extra word (best score 0.6 < 0.8) →
/// drift, with the stale positions and the old hash kept for archaeology.
#[test]
fn insert_inside_span_splits_exact_to_drift() {
    let old = "alpha beta\n";
    let new = "alpha inserted beta\n";
    let (report, outcome) = run_one(
        old,
        new,
        comment("c-000001", "L1-C1", "L1-C11", "alpha beta"),
    );
    assert_eq!((report.considered, report.drifted), (1, 1));
    assert!(outcome.drifted && !outcome.fuzzy);
    assert_eq!(outcome.from_lc, "L1-C1", "stale positions kept");
    assert_eq!(outcome.to_lc, "L1-C11");
    assert_eq!(outcome.target_revision, "0123456789abcdef", "old hash kept");
}

/// Deleting the span (and leaving nothing similar) drifts the comment —
/// still re-anchorable later when the text reappears.
#[test]
fn deleting_the_span_drifts() {
    let old = "keep one\nalpha beta\nkeep two\n";
    let new = "keep one\nkeep two\n";
    let (_, outcome) = run_one(
        old,
        new,
        comment("c-000001", "L2-C1", "L2-C11", "alpha beta"),
    );
    assert!(outcome.drifted);
    assert_eq!(outcome.from_lc, "L2-C1");
    assert_eq!(outcome.to_lc, "L2-C11");
}

/// A mild rename inside the span (same-length word swap) is caught by the
/// fuzzy phase: fresh positions, `fuzzy` flag set, not drifted. The
/// `src_text` itself is never rewritten (asserted at the store level).
#[test]
fn rename_word_inside_span_is_caught_by_fuzzy() {
    let old = "The cat jumps on the table\n";
    let new = "The dog jumps on the table\n";
    let (report, outcome) = run_one(
        old,
        new,
        comment("c-000001", "L1-C1", "L1-C27", "The cat jumps on the table"),
    );
    assert_eq!((report.considered, report.fuzzy, report.drifted), (1, 1, 0));
    assert!(!outcome.drifted && outcome.fuzzy);
    assert_eq!(outcome.from_lc, "L1-C1");
    assert_eq!(
        outcome.to_lc, "L1-C27",
        "same-length swap keeps the span shape"
    );
    assert_eq!(outcome.target_revision, doc_hash(new));
}

/// A heavy rewrite of the span drifts even though the fuzzy phase ran: no
/// same-line-count window reaches the 0.8 threshold.
#[test]
fn heavy_rewrite_of_the_span_drifts() {
    let old = "The cat jumps on the table\n";
    let new = "Completely unrelated prose here\n";
    let (_, outcome) = run_one(
        old,
        new,
        comment("c-000001", "L1-C1", "L1-C27", "The cat jumps on the table"),
    );
    assert!(outcome.drifted && !outcome.fuzzy);
}

/// Fuzzy windows must span EXACTLY the old span's line count: text that
/// survives only split across lines does not re-anchor a one-line span.
#[test]
fn fuzzy_requires_the_same_line_count() {
    let old = "alpha beta\n";
    let new = "alpha\nbeta\n";
    let (_, outcome) = run_one(
        old,
        new,
        comment("c-000001", "L1-C1", "L1-C11", "alpha beta"),
    );
    assert!(outcome.drifted, "the newline-crossing windows are excluded");
}

/// A multi-line span re-anchors fuzzily too: one substitution in the second
/// line keeps the two-line window above the threshold.
#[test]
fn multi_line_span_fuzzy_matches() {
    let old = "alpha beta\ngamma delta\n";
    let new = "alpha beta\ngamma deltX\n";
    let (_, outcome) = run_one(
        old,
        new,
        comment("c-000001", "L1-C1", "L2-C12", "alpha beta\ngamma delta"),
    );
    assert!(!outcome.drifted && outcome.fuzzy);
    assert_eq!(outcome.from_lc, "L1-C1");
    assert_eq!(
        outcome.to_lc, "L2-C12",
        "a one-char swap keeps the span shape"
    );
}

/// Multibyte documents anchor by CHAR, not byte: the exact match converts
/// the byte offset through the char-based line table.
#[test]
fn exact_match_positions_count_chars_not_bytes() {
    let old = "日本語テキスト\nsecond\n";
    let new = "新しい行\n日本語テキスト\nsecond\n";
    let (_, outcome) = run_one(old, new, comment("c-000001", "L1-C3", "L1-C5", "語テ"));
    assert!(!outcome.drifted && !outcome.fuzzy);
    assert_eq!(outcome.from_lc, "L2-C3");
    assert_eq!(outcome.to_lc, "L2-C5");
}

// --- engine: duplicates, ties, ordering -------------------------------------

/// Duplicate occurrences resolve to the one NEAREST the old position.
#[test]
fn duplicate_occurrences_pick_the_nearest() {
    // The comment lived on line 3; after the shuffle, the same text exists
    // on lines 2 and 3 — distance 0 wins.
    let old = "match me\n0123456789\nmatch me\n";
    let new = "0123456789\nmatch me\nmatch me\n";
    let (_, outcome) = run_one(old, new, comment("c-000001", "L3-C1", "L3-C9", "match me"));
    assert!(!outcome.drifted);
    assert_eq!(outcome.from_lc, "L3-C1");
    assert_eq!(outcome.to_lc, "L3-C9");
}

/// An exact TIE in distance resolves to the LOWER position — deterministic
/// for duplicates (here the old position sits exactly between the two
/// occurrences, both distance 10).
#[test]
fn duplicate_ties_prefer_the_lower_position() {
    let old = "012345678\nmatch me\n"; // old position: char 10
    let new = "match me\nzzzzzzzzzz\nmatch me\n"; // occurrences at 0 and 20
    let (_, outcome) = run_one(old, new, comment("c-000001", "L2-C1", "L2-C9", "match me"));
    assert!(!outcome.drifted);
    assert_eq!(outcome.from_lc, "L1-C1", "tie → the lower occurrence");
    assert_eq!(outcome.to_lc, "L1-C9");
}

/// Outcomes come back in old-position order (the spec's processing order),
/// not id order.
#[test]
fn outcomes_are_ordered_by_old_position() {
    let old = "alpha beta\ngamma delta\n";
    let new = "NEW TOP\nalpha beta\ngamma delta\n";
    let report = reanchor(
        old,
        new,
        &[
            comment("c-000001", "L2-C1", "L2-C7", "gamma"), // later position…
            comment("c-000002", "L1-C1", "L1-C6", "alpha"), // …than this one
        ],
    );
    let ids: Vec<&str> = report
        .outcomes
        .iter()
        .map(|outcome| outcome.comment_id.as_str())
        .collect();
    assert_eq!(ids, vec!["c-000002", "c-000001"]);
}

// --- engine: un-drift, fast path, idempotence, guards -----------------------

/// A drifted comment whose text REAPPEARS in a later edit un-drifts: fresh
/// positions, drifted=0, the new hash (drift is not terminal).
#[test]
fn reappearing_text_un_drifts() {
    let mut drifted = comment("c-000001", "L9-C9", "L9-C19", "alpha beta");
    drifted.drifted = true;
    let (report, outcome) = run_one("nothing here\n", "alpha beta\n", drifted);
    assert_eq!((report.considered, report.fuzzy, report.drifted), (1, 0, 0));
    assert!(!outcome.drifted && !outcome.fuzzy);
    assert_eq!(outcome.from_lc, "L1-C1");
    assert_eq!(outcome.to_lc, "L1-C11");
    assert_eq!(outcome.target_revision, doc_hash("alpha beta\n"));
}

/// The prefix-append fast path (old doc a strict prefix of the new one)
/// passes non-drifted anchors through with IDENTICAL positions, and still
/// scans drifted ones (their text may have reappeared in the appended
/// tail) — byte-equal to the slow path, which the spec asks to pin.
#[test]
fn prefix_append_fast_path_equals_the_slow_path() {
    let old = "one\ntwo\n";
    let new = "one\ntwo\nthree tail\nfour\n";
    let settled = comment("c-000001", "L1-C1", "L1-C4", "one");
    let mut gone = comment("c-000002", "L5-C1", "L5-C11", "three tail");
    gone.drifted = true;
    let comments = [settled, gone];

    let fast = reanchor(old, new, &comments);
    let slow = reanchor_slow_path(old, new, &comments);
    assert_eq!(fast, slow, "fast path must be indistinguishable");

    assert_eq!((fast.considered, fast.fuzzy, fast.drifted), (2, 0, 0));
    let settled = fast
        .outcomes
        .iter()
        .find(|outcome| outcome.comment_id == "c-000001")
        .unwrap();
    assert_eq!(
        settled.from_lc, "L1-C1",
        "positions identical under a pure append"
    );
    assert_eq!(settled.to_lc, "L1-C4");
    let un_drifted = fast
        .outcomes
        .iter()
        .find(|outcome| outcome.comment_id == "c-000002")
        .unwrap();
    assert!(
        !un_drifted.drifted,
        "the appended tail re-anchors drifted text"
    );
    assert_eq!(un_drifted.from_lc, "L3-C1");
    assert_eq!(un_drifted.to_lc, "L3-C11");
}

/// Re-anchoring an unchanged document is a no-op outcome-wise: settled
/// comments keep their exact positions (and would write nothing new but the
/// hash, which only moves when the document does), drifted ones stay
/// drifted.
#[test]
fn unchanged_document_is_an_idempotent_noop() {
    let doc = "alpha beta\ngamma delta\n";
    let report = reanchor(
        doc,
        doc,
        &[
            comment("c-000001", "L1-C1", "L1-C6", "alpha"),
            comment("c-000002", "L2-C1", "L2-C6", "gamma"),
        ],
    );
    assert_eq!((report.considered, report.fuzzy, report.drifted), (2, 0, 0));
    for outcome in &report.outcomes {
        assert!(!outcome.drifted);
        assert_eq!(outcome.target_revision, doc_hash(doc));
    }
    let by_id = |id: &str| {
        report
            .outcomes
            .iter()
            .find(|outcome| outcome.comment_id == id)
            .unwrap()
    };
    assert_eq!(
        (
            by_id("c-000001").from_lc.as_str(),
            by_id("c-000001").to_lc.as_str()
        ),
        ("L1-C1", "L1-C6")
    );
    assert_eq!(
        (
            by_id("c-000002").from_lc.as_str(),
            by_id("c-000002").to_lc.as_str()
        ),
        ("L2-C1", "L2-C6")
    );
}

/// Degenerate inputs drift deterministically instead of panicking or
/// "matching everywhere": an empty quote, and a corrupt (reversed) stored
/// span.
#[test]
fn empty_quote_and_corrupt_spans_drift_deterministically() {
    let old = "alpha beta\n";
    let new = "more\nalpha beta\n";
    let empty = comment("c-000001", "L1-C1", "L1-C1", "");
    let (_, outcome) = run_one(old, new, empty);
    assert!(outcome.drifted, "an empty quote has no text to find");

    let reversed = comment("c-000002", "L2-C1", "L1-C5", "alpha");
    let (_, outcome) = run_one(old, new, reversed);
    assert!(outcome.drifted, "a reversed stored span is unusable");
}

/// A corrupt (unparseable) stored anchor falls back to the document origin
/// as the proximity hint — the exact phase still works (the quote is the
/// truth), here matching at the top of the document.
#[test]
fn unparseable_anchor_falls_back_to_the_origin_hint() {
    let old = "alpha beta\n";
    let new = "gamma\nalpha beta\n";
    let corrupt = comment("c-000001", "garbage", "L1-C6", "alpha");
    let (_, outcome) = run_one(old, new, corrupt);
    assert!(!outcome.drifted);
    assert_eq!(outcome.from_lc, "L2-C1");
    assert_eq!(outcome.to_lc, "L2-C6");
}

/// Verifier Finding 1 (regression): a quote LONGER than the new document
/// cannot window over it — the fuzzy phase is skipped entirely and the
/// comment drifts deterministically (`0..=saturating_sub(0)` used to
/// iterate once and slice `start..start + len` past the end of the doc).
#[test]
fn quote_longer_than_the_new_document_drifts_without_panicking() {
    let (_, outcome) = run_one(
        "abcdefghij\nzz\n",
        "short\n",
        comment("c-000001", "L1-C1", "L1-C11", "abcdefghij"),
    );
    assert!(outcome.drifted && !outcome.fuzzy);
    assert_eq!(outcome.from_lc, "L1-C1", "stale positions kept");
    assert_eq!(outcome.to_lc, "L1-C11");
    assert_eq!(outcome.target_revision, "0123456789abcdef", "old hash kept");
}

/// Boundary probes around the fuzzy window arithmetic on tiny documents:
/// an EMPTY new document, a one-char document shorter than the quote, and
/// a quote exactly as long as the new document (the `0..=len - len` edge,
/// where the single window's `end == new_chars.len()` must stay a legal
/// slice bound) — all resolve deterministically, none slice out of range.
#[test]
fn tiny_documents_and_equal_length_quotes_resolve_deterministically() {
    // Empty new document: the guard drifts before any window arithmetic.
    let (_, outcome) = run_one(
        "alpha beta\n",
        "",
        comment("c-000001", "L1-C1", "L1-C6", "alpha"),
    );
    assert!(outcome.drifted && !outcome.fuzzy);

    // One-char line: the quote (5 chars) exceeds the 2-char document.
    let (_, outcome) = run_one(
        "alpha beta\n",
        "x\n",
        comment("c-000002", "L1-C1", "L1-C6", "alpha"),
    );
    assert!(outcome.drifted && !outcome.fuzzy);

    // Quote exactly as long as the document (4 == 4 chars): the boundary
    // window `0..=0` scores once — 0.75 < 0.8 here → drift, not a panic.
    let (_, outcome) = run_one(
        "oneX\n",
        "one\n",
        comment("c-000003", "L1-C1", "L1-C5", "oneX"),
    );
    assert!(outcome.drifted && !outcome.fuzzy);
    assert_eq!(outcome.from_lc, "L1-C1", "stale positions kept");
    assert_eq!(outcome.target_revision, "0123456789abcdef", "old hash kept");
}

// --- store integration -------------------------------------------------------

/// A content write re-anchors the target document's comments in the SAME
/// transaction: shifted positions, the new document hash, drifted=0 — and
/// the other document's comments are untouched.
#[test]
fn content_write_reanchors_target_comments_in_place() {
    let (_tmp, store) = project();
    let id = new_ticket(&store);
    store
        .set_ticket_content(&id, ContentTarget::Desc, "alpha beta\ngamma delta\n")
        .unwrap();
    store
        .set_ticket_content(&id, ContentTarget::Spec, "spec line\n")
        .unwrap();
    use ticket::comments::Anchor;
    let anchor = |line: usize, char: usize| Anchor { line, char };
    store
        .add_comment(
            &id,
            ContentTarget::Desc,
            anchor(1, 1),
            anchor(1, 6),
            None,
            "on desc",
        )
        .unwrap();
    let spec_comment = store
        .add_comment(
            &id,
            ContentTarget::Spec,
            anchor(1, 1),
            anchor(1, 5),
            None,
            "on spec",
        )
        .unwrap()
        .0;

    let write = store
        .set_ticket_content(
            &id,
            ContentTarget::Desc,
            "NEW TOP\nalpha beta\ngamma delta\n",
        )
        .unwrap();
    assert_eq!(
        write.reanchor.considered, 1,
        "only the desc comment is examined"
    );
    assert_eq!(write.reanchor.reanchored(), 1);
    assert_eq!(write.reanchor.drifted, 0);

    let comments = store.list_comments(&id, &CommentFilter::default()).unwrap();
    let desc = comments.iter().find(|c| c.target == "desc").unwrap();
    assert_eq!(desc.from_lc, "L2-C1", "position recomputed as a hint");
    assert_eq!(desc.to_lc, "L2-C6");
    assert_eq!(desc.target_revision, write.new.desc_hash);
    assert!(!desc.drifted);
    assert_column_matches_read_time(&store, &id);

    let spec_row = comments.iter().find(|c| c.id == spec_comment.id).unwrap();
    assert_eq!(
        spec_row.from_lc, "L1-C1",
        "the OTHER target's comments are untouched"
    );
    assert_eq!(spec_row.target_revision, write.new.spec_hash);
}

/// Atomicity probe: a trigger poisons every comment UPDATE inside the
/// write; the whole transaction (doc row included — its UPDATE ran first)
/// rolls back, leaving the ticket and the comments byte-identical.
#[test]
fn reanchoring_lands_in_the_same_transaction_as_the_doc_row() {
    let (_tmp, store) = project();
    let id = new_ticket(&store);
    store
        .set_ticket_content(&id, ContentTarget::Desc, "alpha beta\n")
        .unwrap();
    use ticket::comments::Anchor;
    store
        .add_comment(
            &id,
            ContentTarget::Desc,
            Anchor { line: 1, char: 1 },
            Anchor { line: 1, char: 6 },
            None,
            "remark",
        )
        .unwrap();
    let before_ticket = store.get_ticket(&id).unwrap().unwrap();
    let before_comments = store.list_comments(&id, &CommentFilter::default()).unwrap();

    store
        .conn()
        .execute_batch(
            "CREATE TRIGGER poison_reanchor BEFORE UPDATE ON comments \
             BEGIN SELECT RAISE(ABORT, 'poisoned comment update'); END",
        )
        .unwrap();
    let err = store
        .set_ticket_content(&id, ContentTarget::Desc, "alpha beta\nand more\n")
        .unwrap_err();
    assert_eq!(err.kind, ticket::error::ErrorKind::Storage);
    assert!(
        err.message.contains("poisoned comment update"),
        "{}",
        err.message
    );

    let after_ticket = store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(
        after_ticket, before_ticket,
        "the doc-row UPDATE rolled back with the poisoned comment rows"
    );
    let after_comments = store.list_comments(&id, &CommentFilter::default()).unwrap();
    assert_eq!(after_comments, before_comments);
}

/// The full drift lifecycle at the store level, with the
/// column-vs-read-time coherence asserted after EVERY write: re-anchored →
/// heavy rewrite drifts (old hash + stale positions kept) → restoring the
/// text un-drifts.
#[test]
fn drift_and_un_drift_keep_the_column_and_read_time_agreeing() {
    let (_tmp, store) = project();
    let id = new_ticket(&store);
    let v1 = "The cat jumps on the table\nThe end\n";
    store
        .set_ticket_content(&id, ContentTarget::Desc, v1)
        .unwrap();
    use ticket::comments::Anchor;
    let added = store
        .add_comment(
            &id,
            ContentTarget::Desc,
            Anchor { line: 1, char: 1 },
            Anchor { line: 1, char: 27 },
            None,
            "watch this",
        )
        .unwrap()
        .0;
    let pinned_hash = added.target_revision.clone();

    // Heavy rewrite: nothing similar survives → drift.
    let write = store
        .set_ticket_content(
            &id,
            ContentTarget::Desc,
            "Completely unrelated prose here\nBye\n",
        )
        .unwrap();
    assert_eq!(
        (write.reanchor.drifted, write.reanchor.reanchored()),
        (1, 0)
    );
    let drifted = store
        .list_comments(&id, &CommentFilter::default())
        .unwrap()
        .remove(0);
    assert!(drifted.drifted);
    assert_eq!(
        drifted.target_revision, pinned_hash,
        "the old hash names the revision of the stale positions"
    );
    assert_eq!(
        drifted.from_lc, "L1-C1",
        "stale positions kept for archaeology"
    );
    assert_column_matches_read_time(&store, &id);

    // Restore the text: un-drift with fresh positions and the new hash.
    let write = store
        .set_ticket_content(&id, ContentTarget::Desc, v1)
        .unwrap();
    assert_eq!(
        (write.reanchor.drifted, write.reanchor.reanchored()),
        (0, 1)
    );
    let back = store
        .list_comments(&id, &CommentFilter::default())
        .unwrap()
        .remove(0);
    assert!(!back.drifted);
    assert_eq!(back.from_lc, "L1-C1");
    assert_eq!(back.to_lc, "L1-C27");
    assert_eq!(back.target_revision, write.new.desc_hash);
    assert_column_matches_read_time(&store, &id);
}

/// Verifier Finding 1 (regression, store level): shortening a document
/// BELOW a comment's quote length must LAND — the write succeeds, the
/// comment drifts (nothing similar remains to find), and the stale
/// positions and old hash are kept. Before the guard this panicked inside
/// the write transaction and the write could never succeed.
#[test]
fn shortening_below_the_quote_length_drifts_instead_of_panicking() {
    let (_tmp, store) = project();
    let id = new_ticket(&store);
    store
        .set_ticket_content(&id, ContentTarget::Desc, "abcdefghij\nzz\n")
        .unwrap();
    use ticket::comments::Anchor;
    let added = store
        .add_comment(
            &id,
            ContentTarget::Desc,
            Anchor { line: 1, char: 1 },
            Anchor { line: 1, char: 11 },
            None,
            "watch the whole first line",
        )
        .unwrap()
        .0;
    let pinned_hash = added.target_revision.clone();

    let write = store
        .set_ticket_content(&id, ContentTarget::Desc, "short\n")
        .unwrap();
    assert_eq!(
        (
            write.reanchor.considered,
            write.reanchor.drifted,
            write.reanchor.reanchored()
        ),
        (1, 1, 0)
    );

    let drifted = store
        .list_comments(&id, &CommentFilter::default())
        .unwrap()
        .remove(0);
    assert!(drifted.drifted);
    assert_eq!(drifted.from_lc, "L1-C1", "stale positions kept");
    assert_eq!(drifted.to_lc, "L1-C11");
    assert_eq!(drifted.target_revision, pinned_hash, "old hash kept");
    assert_eq!(
        drifted.src_text, "abcdefghij",
        "the quote is never rewritten"
    );
    assert_column_matches_read_time(&store, &id);
}

/// Fuzzy re-anchoring updates ONLY the positions: the stored `src_text`
/// stays the human's original quote.
#[test]
fn fuzzy_reanchor_preserves_src_text() {
    let (_tmp, store) = project();
    let id = new_ticket(&store);
    store
        .set_ticket_content(&id, ContentTarget::Desc, "The cat jumps on the table\n")
        .unwrap();
    use ticket::comments::Anchor;
    store
        .add_comment(
            &id,
            ContentTarget::Desc,
            Anchor { line: 1, char: 1 },
            Anchor { line: 1, char: 27 },
            None,
            "mild edit expected",
        )
        .unwrap();
    let write = store
        .set_ticket_content(&id, ContentTarget::Desc, "The dog jumps on the table\n")
        .unwrap();
    assert_eq!((write.reanchor.fuzzy, write.reanchor.drifted), (1, 0));
    let c = store
        .list_comments(&id, &CommentFilter::default())
        .unwrap()
        .remove(0);
    assert_eq!(
        c.src_text, "The cat jumps on the table",
        "the quote is never rewritten"
    );
    assert_eq!(c.from_lc, "L1-C1");
    assert_eq!(c.to_lc, "L1-C27");
    assert!(!c.drifted);
    assert_column_matches_read_time(&store, &id);
}

/// A canonically-identical write is a no-op BEFORE re-anchoring: no comment
/// row is examined or written (idempotence at the store seam) and the
/// report is empty.
#[test]
fn noop_write_reamins_a_zero_write_with_comments_present() {
    let (_tmp, store) = project();
    let id = new_ticket(&store);
    store
        .set_ticket_content(&id, ContentTarget::Desc, "alpha beta\n")
        .unwrap();
    use ticket::comments::Anchor;
    store
        .add_comment(
            &id,
            ContentTarget::Desc,
            Anchor { line: 1, char: 1 },
            Anchor { line: 1, char: 6 },
            None,
            "r",
        )
        .unwrap();
    let before = store.list_comments(&id, &CommentFilter::default()).unwrap();

    let write = store
        .set_ticket_content(&id, ContentTarget::Desc, "alpha beta\r\n\n\n")
        .unwrap();
    assert_eq!(write.old, write.new);
    assert!(
        write.reanchor.is_empty(),
        "no comment examined, none written"
    );
    assert_eq!(
        store.list_comments(&id, &CommentFilter::default()).unwrap(),
        before
    );
}

/// A zero-comment write reports nothing (the summary line keeps its exact
/// pre-TCK-0014 bytes), and removed comments are NOT re-anchored — hidden
/// rows keep their last-live anchors.
#[test]
fn zero_comment_writes_and_removed_comments_are_untouched() {
    let (_tmp, store) = project();
    let id = new_ticket(&store);
    let write = store
        .set_ticket_content(&id, ContentTarget::Desc, "fresh\n")
        .unwrap();
    assert!(write.reanchor.is_empty());

    store
        .set_ticket_content(&id, ContentTarget::Desc, "alpha beta\n")
        .unwrap();
    use ticket::comments::Anchor;
    let c = store
        .add_comment(
            &id,
            ContentTarget::Desc,
            Anchor { line: 1, char: 1 },
            Anchor { line: 1, char: 6 },
            None,
            "to be removed",
        )
        .unwrap()
        .0;
    store.remove_comment(&id, &c.id).unwrap();
    store
        .set_ticket_content(&id, ContentTarget::Desc, "moved on\n")
        .unwrap();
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
    assert_eq!(all[0].from_lc, "L1-C1", "the tombstone's anchor is history");
    assert_eq!(all[0].target_revision, c.target_revision);
    assert!(!all[0].drifted);
}

// --- command layer: summary line + JSON envelope ------------------------------

use crate::common;

use std::io::Cursor;

use common::Fixture;
use ticket::model::Ticket;
use ticket::task::{content_with, ContentOp};

fn set_desc(
    resolved: &mut ticket::project::resolution::ResolvedProject,
    id: &str,
    body: &str,
) -> ticket::envelope::Output {
    content_with(
        resolved,
        id,
        ContentTarget::Desc,
        ContentOp::Set,
        Cursor::new(body.as_bytes().to_vec()),
        false,
    )
    .unwrap()
}

/// The TCK-0006 bytes survive zero-comment writes exactly (markdown AND
/// JSON), and the TCK-0014 segment/fields appear only once the target has
/// comments — with values matching the persisted outcome.
#[test]
fn summary_line_and_json_carry_reanchor_only_when_comments_exist() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let t5 = fx.id(5);

    // TCK-0005 is the comment-free ticket: a plain write, byte-exact.
    let before = resolved.store.get_ticket(&t5).unwrap().unwrap();
    let out = set_desc(&mut resolved, &t5, "alpha beta\n");
    let after = resolved.store.get_ticket(&t5).unwrap().unwrap();
    let expected = format!(
        "desc: 0 → 1 lines · hash {}→{} · rev {}→{}",
        &before.desc_hash[..4],
        &after.desc_hash[..4],
        &before.revision[..8],
        &after.revision[..8],
    );
    assert_eq!(out.markdown, expected, "the exact pre-TCK-0014 line");
    assert!(
        out.data.get("reanchor").is_none(),
        "JSON keeps its exact shape"
    );

    // Now the target HAS a comment anchored on `alpha`; insert above it.
    // (The fixture seeded c-000001..c-000008 with raw SQL without touching
    // the `comment` counter — align it before allocating through the store.)
    resolved
        .store
        .conn()
        .execute_batch(
            "INSERT INTO counters(name, value) VALUES ('comment', 8) \
             ON CONFLICT(name) DO UPDATE SET value = 8",
        )
        .unwrap();
    use ticket::comments::Anchor;
    resolved
        .store
        .add_comment(
            &t5,
            ContentTarget::Desc,
            Anchor { line: 1, char: 1 },
            Anchor { line: 1, char: 6 },
            None,
            "watch the shift",
        )
        .unwrap();
    let before = resolved.store.get_ticket(&t5).unwrap().unwrap();
    let out = set_desc(&mut resolved, &t5, "NEW TOP\nalpha beta\n");
    let after = resolved.store.get_ticket(&t5).unwrap().unwrap();
    let expected = format!(
        "desc: 1 → 2 lines · hash {}→{} · rev {}→{} · comments: 1 re-anchored (0 fuzzy), 0 drifted",
        &before.desc_hash[..4],
        &after.desc_hash[..4],
        &before.revision[..8],
        &after.revision[..8],
    );
    assert_eq!(out.markdown, expected, "the extended line, byte-exact");
    assert_eq!(out.data["reanchor"]["considered"], 1);
    assert_eq!(out.data["reanchor"]["reanchored"], 1);
    assert_eq!(out.data["reanchor"]["fuzzy"], 0);
    assert_eq!(out.data["reanchor"]["drifted"], 0);

    // The persisted row backs the report (the TCK-0013 read path agrees).
    let ticket = store_ticket(&resolved, &t5);
    let comments = resolved
        .store
        .list_comments(&t5, &CommentFilter::default())
        .unwrap();
    assert_eq!(comments[0].from_lc, "L2-C1");
    assert_eq!(comments[0].target_revision, ticket.desc_hash);
    assert_column_matches_read_time(&resolved.store, &t5);
}

fn store_ticket(resolved: &ticket::project::resolution::ResolvedProject, id: &str) -> Ticket {
    resolved.store.get_ticket(id).unwrap().unwrap()
}

// --- the report (TCK-5mw7) -----------------------------------------------------

/// A report comment is stored as a spec comment with `doc = 'report'`: a
/// write to one of the two documents never moves the other's comments.
#[test]
fn report_and_spec_comments_re_anchor_apart() {
    use ticket::comments::Anchor;
    let (_tmp, store) = project();
    let id = new_ticket(&store);
    // The same text in all three, so a wrong filter would find the quote.
    let text = "alpha beta\n";
    let moved = "NEW TOP\nalpha beta\n";
    let targets = [
        ContentTarget::Desc,
        ContentTarget::Spec,
        ContentTarget::Report,
    ];
    for target in targets {
        store.set_ticket_content(&id, target, text).unwrap();
        let from = Anchor { line: 1, char: 1 };
        let to = Anchor { line: 1, char: 6 };
        let (comment, _) = store
            .add_comment(&id, target, from, to, None, "a remark")
            .unwrap();
        assert_eq!(comment.target, target.as_str());
        let ticket = store.get_ticket(&id).unwrap().unwrap();
        assert_eq!(comment.target_revision, target.hash(&ticket));
        assert_eq!(comment.src_text, "alpha");
    }
    let lines = |store: &Store| -> Vec<String> {
        assert_column_matches_read_time(store, &id);
        store
            .list_comments(&id, &CommentFilter::default())
            .unwrap()
            .into_iter()
            .map(|comment| {
                assert!(!comment.drifted);
                format!("{} {}", comment.target, comment.from_lc)
            })
            .collect()
    };
    for (index, target) in targets.into_iter().enumerate().rev() {
        let write = store.set_ticket_content(&id, target, moved).unwrap();
        assert_eq!(write.reanchor.considered, 1, "{target:?}");
        let want: Vec<String> = targets
            .iter()
            .enumerate()
            .map(|(at, target)| {
                let line = if at >= index { 2 } else { 1 };
                format!("{} L{line}-C1", target.as_str())
            })
            .collect();
        assert_eq!(lines(&store), want);
    }

    // Drift and back, alone.
    let report = |store: &Store| {
        let filter = CommentFilter {
            target: Some(ContentTarget::Report),
            ..CommentFilter::default()
        };
        let mut rows = store.list_comments(&id, &filter).unwrap();
        assert_eq!(rows.len(), 1);
        rows.remove(0)
    };
    let pinned = report(&store).target_revision;
    let write = store
        .set_ticket_content(&id, ContentTarget::Report, "Nothing left.\n")
        .unwrap();
    assert_eq!(write.reanchor.drifted, 1);
    let drifted = report(&store);
    assert!(drifted.drifted);
    assert_eq!(drifted.target_revision, pinned);
    let spec = CommentFilter {
        target: Some(ContentTarget::Spec),
        ..CommentFilter::default()
    };
    let spec = store.list_comments(&id, &spec).unwrap();
    assert_eq!(spec.len(), 1, "a spec filter has no report comment");
    assert!(!spec[0].drifted);
    let write = store
        .set_ticket_content(&id, ContentTarget::Report, text)
        .unwrap();
    assert_eq!(write.reanchor.reanchored(), 1);
    let back = report(&store);
    assert!(!back.drifted);
    assert_eq!(back.target_revision, write.new.report_hash);
    assert_column_matches_read_time(&store, &id);
}
