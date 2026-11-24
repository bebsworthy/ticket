//! TCK-0004 store-level tests: ID allocation (sequence, concurrency,
//! rollback semantics), merge-patch application, closed-at lifecycle,
//! strictly-monotonic `modified_at`, soft delete/restore (exact prior
//! state), store-level list filters (the surface TCK-0009 consumes), counts
//! and derived links, and purge cascades. TCK-0128: ids are random hash
//! ids (`TCK-k3v9`, deterministic under `Store::with_id_seed`); `num` is a
//! local insertion sequence; legacy ids resolve through `ticket_aliases`.
//!
//! Hermeticity: one tempdir project per test, raw SQL only where a failure
//! must be forced (the RAISE trigger / dependents seeding) — the same
//! convention tests/engine/store/open.rs established.

use std::thread;

use rusqlite::params;
use tempfile::tempdir;

use ticket::error::ErrorKind;
use ticket::hashes::{doc_hash, revision};
use ticket::ids::is_hash_id;
use ticket::model::{Ticket, TicketStatus};
use ticket::store::{DeletedFilter, NewTicket, Store, TicketFilter, TicketPatch};

fn new_ticket(title: &str) -> NewTicket {
    NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: None,
        release: None,
    }
}

fn create(store: &Store, title: &str) -> Ticket {
    store
        .create_ticket("TCK", new_ticket(title))
        .unwrap_or_else(|err| panic!("create {title:?}: {err}"))
}

// --- ID allocation -----------------------------------------------------------

#[test]
fn ids_are_hash_ids_with_a_local_sequence_and_rows_start_clean() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let first = create(&store, "First");
    assert!(is_hash_id("TCK", &first.id), "{}", first.id);
    assert_eq!(
        first.id.len(),
        "TCK-".len() + 4,
        "4-char suffix while small"
    );
    assert_eq!(first.num, 1, "num is the local insertion sequence");
    let second = create(&store, "Second");
    assert!(is_hash_id("TCK", &second.id));
    assert_ne!(first.id, second.id);
    assert_eq!(second.num, 2);
    // Fresh rows: created == modified, no closed_at, empty content — and
    // real hashes (TCK-0005): empty documents hash to the empty-string
    // vector, revision from them + the initial metadata.
    assert_eq!(first.created_at, first.modified_at);
    assert_eq!(first.closed_at, None);
    assert_eq!(first.was, None, "born with a hash id: no alias");
    assert_eq!(first.description, "");
    assert_eq!(first.spec, "");
    assert_eq!(first.desc_hash, doc_hash(""));
    assert_eq!(first.spec_hash, doc_hash(""));
    assert_eq!(first.revision, revision(&first));
    assert_eq!(first.deleted_at, None);
    // Per-project: a second store on the same root continues the local
    // sequence (same database, fresh connection — the counter lives there).
    let reopened = Store::open(tmp.path()).unwrap();
    assert_eq!(create(&reopened, "Third").num, 3);
}

/// TCK-0128 allocation: a draw never yields an all-digit suffix (that shape
/// is reserved for legacy ids), and the stored row count drives the
/// birthday-rule widening. Seeded determinism lives in `tests/engine/store/ids.rs`; the
/// pure `suffix_len` thresholds in the `src/ids.rs` unit tests.
#[test]
fn allocation_never_issues_all_digit_ids_and_widens_with_the_row_count() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap().with_id_seed(42);
    let ids: Vec<String> = (0..30)
        .map(|i| create(&store, &format!("t{i}")).id)
        .collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "no duplicates");
    for id in &ids {
        assert!(is_hash_id("TCK", id), "{id}");
        let suffix = id.rsplit_once('-').unwrap().1;
        assert!(!suffix.bytes().all(|b| b.is_ascii_digit()), "{id}");
    }
    // The birthday rule widens the suffix as the project grows.
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap().with_id_seed(9);
    store
        .conn()
        .execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 724) \
             INSERT INTO tickets (id, num, title, status, created_at, modified_at, desc_hash, \
             spec_hash, revision) SELECT 'TCK-x' || i, i, 't', 'todo', \
             '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'd', 's', 'r' FROM n",
        )
        .unwrap();
    let wide = create(&store, "The 725th");
    assert!(is_hash_id("TCK", &wide.id), "{}", wide.id);
    assert_eq!(wide.id.len(), "TCK-".len() + 5, "{}", wide.id);
}

/// TCK-0128 alias resolution: canonical case, legacy aliases, and the
/// canonical spelling for unknown ids (the caller's NotFound names it).
#[test]
fn resolve_ticket_id_folds_case_and_follows_aliases() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Migrated");
    let upper = format!(
        "tck-{}",
        ticket.id.rsplit_once('-').unwrap().1.to_ascii_uppercase()
    );
    assert_eq!(store.resolve_ticket_id(&upper).unwrap(), ticket.id);
    assert_eq!(store.resolve_ticket_id(&ticket.id).unwrap(), ticket.id);
    store.record_alias("TCK-0042", &ticket.id).unwrap();
    assert_eq!(store.resolve_ticket_id("TCK-0042").unwrap(), ticket.id);
    assert_eq!(store.resolve_ticket_id("tck-0042").unwrap(), ticket.id);
    assert_eq!(
        store
            .get_ticket(&ticket.id)
            .unwrap()
            .unwrap()
            .was
            .as_deref(),
        Some("TCK-0042"),
        "the row carries its alias"
    );
    // Idempotent for the same pair; a conflicting re-point is refused.
    store.record_alias("TCK-0042", &ticket.id).unwrap();
    let other = create(&store, "Other");
    assert_eq!(
        store.record_alias("TCK-0042", &other.id).unwrap_err().kind,
        ErrorKind::Conflict
    );
    // Unknown: the canonical spelling comes back.
    assert_eq!(store.resolve_ticket_id(" tck-ZZZZ ").unwrap(), "TCK-zzzz");
    assert_eq!(store.resolve_ticket_id("TCK-0099").unwrap(), "TCK-0099");
}

#[test]
fn concurrent_creates_produce_no_duplicate_ids() {
    let tmp = tempdir().unwrap();
    Store::open(tmp.path()).unwrap(); // create + seed before racing
    let root = tmp.path().to_path_buf();
    let spawn = |root: std::path::PathBuf, prefix: &'static str| {
        thread::spawn(move || {
            // Separate connection, as a second process would have.
            let store = Store::open(&root).unwrap();
            (0..25)
                .map(|i| {
                    store
                        .create_ticket("TCK", new_ticket(&format!("{prefix}-{i}")))
                        .unwrap_or_else(|err| panic!("concurrent create: {err}"))
                        .num
                })
                .collect::<Vec<_>>()
        })
    };
    let a = spawn(root.clone(), "a");
    let b = spawn(root, "b");
    let mut nums = a.join().unwrap();
    nums.extend(b.join().unwrap());
    nums.sort_unstable();
    nums.dedup();
    // Exactly 1..=50: no duplicates, no lost updates, no gaps (allocation +
    // insert are one transaction, so a crash/rollback consumes nothing).
    assert_eq!(nums, (1..=50).collect::<Vec<_>>(), "duplicates or gaps");
}

/// TCK-r5p0: two handles seeded alike draw the SAME id stream, so whichever
/// commits second always finds the other's row under its own `BEGIN
/// IMMEDIATE` and must redraw — a guaranteed collision, whatever the
/// interleaving (the barrier only adds real lock contention).
#[test]
fn same_seed_handles_racing_redraw_on_every_collision() {
    let tmp = tempdir().unwrap();
    Store::open(tmp.path()).unwrap(); // create + migrate before racing
    let root = tmp.path().to_path_buf();
    // The premise: each handle owns an identical stream.
    let first = || {
        let probe = tempdir().unwrap();
        Store::open(probe.path())
            .unwrap()
            .with_id_seed(7)
            .create_ticket("TCK", new_ticket("probe"))
            .unwrap()
            .id
    };
    assert_eq!(first(), first(), "same seed, same first draw");

    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let spawn = |prefix: &'static str| {
        let root = root.clone();
        let barrier = barrier.clone();
        thread::spawn(move || {
            let store = Store::open(&root).unwrap().with_id_seed(7);
            barrier.wait();
            (0..10)
                .map(|i| {
                    store
                        .create_ticket("TCK", new_ticket(&format!("{prefix}-{i}")))
                        .unwrap_or_else(|err| panic!("same-seed create: {err}"))
                        .id
                })
                .collect::<Vec<_>>()
        })
    };
    let a = spawn("a");
    let b = spawn("b");
    let mut ids = a.join().unwrap();
    ids.extend(b.join().unwrap());
    assert_eq!(ids.len(), 20);
    let mut distinct = ids.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        20,
        "a same-seed collision was not redrawn: {ids:?}"
    );
    assert!(ids.iter().all(|id| is_hash_id("TCK", id)), "{ids:?}");
}

/// The gap choice, documented (TCK-0004 spec "Tests"): allocation and
/// INSERT share one `BEGIN IMMEDIATE` transaction, so an insert failure
/// rolls the counter back too — the would-be number was never *assigned*,
/// and the next create takes it. Gaps (never reuse) arise from purge, which
/// removes the row but does not free the number.
#[test]
fn insert_failure_rolls_the_allocation_back_and_purge_never_frees_numbers() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    create(&store, "Survivor"); // num 1

    // Force the INSERT (not the counter update) to fail.
    store
        .conn()
        .execute_batch(
            "CREATE TRIGGER fail_ticket_insert BEFORE INSERT ON tickets \
             BEGIN SELECT RAISE(ABORT, 'forced insert failure'); END;",
        )
        .unwrap();
    let err = store
        .create_ticket("TCK", new_ticket("Doomed"))
        .expect_err("trigger must abort the insert");
    assert_eq!(err.kind, ErrorKind::Storage);
    store
        .conn()
        .execute_batch("DROP TRIGGER fail_ticket_insert")
        .unwrap();

    // Counter was rolled back with the insert: the next create takes the
    // local number the failed one would have used (never assigned).
    let next = create(&store, "After failure");
    assert_eq!(next.num, 2);

    // Purge removes the row but never frees the local number.
    store.purge_ticket(&next.id).unwrap();
    let after_purge = create(&store, "After purge");
    assert_eq!(after_purge.num, 3);
    assert!(store.get_ticket(&next.id).unwrap().is_none());
}

#[test]
fn create_with_initial_closed_status_sets_closed_at() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let input = NewTicket {
        title: "Born done".to_string(),
        status: TicketStatus::Done,
        theme: None,
        release: None,
    };
    let ticket = store.create_ticket("TCK", input).unwrap();
    assert_eq!(
        ticket.closed_at.as_deref(),
        Some(ticket.created_at.as_str())
    );
}

#[test]
fn create_validates_title_and_theme_before_writing() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let mut blank = new_ticket("   ");
    let err = store.create_ticket("TCK", blank.clone()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("title"));
    blank.title = "two\nlines".to_string();
    assert!(store
        .create_ticket("TCK", blank)
        .unwrap_err()
        .message
        .contains("single line"));

    let mut unknown_theme = new_ticket("Themed");
    unknown_theme.theme = Some("no-such-theme".to_string());
    let err = store.create_ticket("TCK", unknown_theme).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("unknown theme"), "{}", err.message);
    // Nothing was written by the failed creates.
    assert_eq!(
        store.list_tickets(&TicketFilter::default()).unwrap().len(),
        0
    );

    let mut seeded = new_ticket("Themed ok");
    seeded.theme = Some("storage".to_string());
    assert_eq!(
        store.create_ticket("TCK", seeded).unwrap().theme.as_deref(),
        Some("storage")
    );
}

// --- merge-patch application -------------------------------------------------

#[test]
fn update_applies_each_field_and_reports_before_after() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Original");
    let id = ticket.id.clone();

    let patch = TicketPatch {
        position: None,
        title: Some("Renamed".to_string()),
        status: Some(TicketStatus::Doing),
        theme: Some(Some("cli".to_string())),
        release: Some(Some(3)),
        assignee: None,
        expect_assignee: Default::default(),
        expect_revision: Default::default(),
        reason: None,
    };
    let (old, new) = store.update_ticket(&id, &patch).unwrap();
    assert_eq!(old.title, "Original");
    assert_eq!(new.title, "Renamed");
    assert_eq!(new.status, "doing");
    assert_eq!(new.theme.as_deref(), Some("cli"));
    assert_eq!(new.release, Some(3));
    assert!(new.modified_at > old.modified_at);
    // created_at never moves.
    assert_eq!(new.created_at, old.created_at);
    // Hashes (TCK-0005): metadata changed → new revision, recomputed via
    // the public functions; doc hashes reproduce themselves.
    assert_ne!(new.revision, old.revision);
    assert_eq!(new.revision, revision(&new));
    assert_eq!(
        new.desc_hash, old.desc_hash,
        "doc hashes stable on metadata updates"
    );

    // Null clears the optional fields.
    let clear = TicketPatch {
        theme: Some(None),
        release: Some(None),
        ..TicketPatch::default()
    };
    let (_, new) = store.update_ticket(&id, &clear).unwrap();
    assert_eq!(new.theme, None);
    assert_eq!(new.release, None);

    // Unknown ticket.
    let err = store.update_ticket("TCK-zzzz", &clear).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn update_with_empty_patch_writes_nothing() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Stable");
    let (old, new) = store
        .update_ticket(&ticket.id, &TicketPatch::default())
        .unwrap();
    assert_eq!(old, new, "an empty patch is a read-only no-op");
    assert_eq!(
        new.modified_at, ticket.modified_at,
        "modified_at not bumped"
    );
}

#[test]
fn update_rejects_bad_titles_and_unknown_themes() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Valid");
    let bad_title = TicketPatch {
        title: Some("".to_string()),
        ..TicketPatch::default()
    };
    assert_eq!(
        store
            .update_ticket(&ticket.id, &bad_title)
            .unwrap_err()
            .kind,
        ErrorKind::Invalid
    );
    let bad_theme = TicketPatch {
        theme: Some(Some("ghost".to_string())),
        ..TicketPatch::default()
    };
    let err = store.update_ticket(&ticket.id, &bad_theme).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("unknown theme"));
    // Nothing applied.
    assert_eq!(
        store.get_ticket(&ticket.id).unwrap().unwrap().theme,
        None,
        "failed patch must not partially apply"
    );
}

// --- closed_at lifecycle -----------------------------------------------------

#[test]
fn closed_at_is_set_refreshed_and_cleared_across_transitions() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Lifecycle");
    let id = ticket.id.clone();
    let set = |status: TicketStatus| {
        store
            .update_ticket(
                &id,
                &TicketPatch {
                    status: Some(status),
                    ..TicketPatch::default()
                },
            )
            .unwrap()
            .1
    };

    // todo → done: closed_at set to the new modified_at.
    let done = set(TicketStatus::Done);
    assert_eq!(done.closed_at.as_deref(), Some(done.modified_at.as_str()));

    // done → todo: cleared.
    let reopened = set(TicketStatus::Todo);
    assert_eq!(reopened.closed_at, None);

    // todo → canceled: set again.
    let canceled = set(TicketStatus::Canceled);
    assert_eq!(
        canceled.closed_at.as_deref(),
        Some(canceled.modified_at.as_str())
    );

    // canceled → done: closed→closed MOVES the timestamp.
    let redone = set(TicketStatus::Done);
    assert_eq!(
        redone.closed_at.as_deref(),
        Some(redone.modified_at.as_str())
    );
    assert_ne!(redone.closed_at, canceled.closed_at);

    // done → done (same value): not a transition; closed_at preserved.
    let same = set(TicketStatus::Done);
    assert_eq!(same.closed_at, redone.closed_at);
    assert_eq!(same.modified_at, redone.modified_at, "no write happened");

    // any → any is allowed (open ↔ open).
    assert_eq!(set(TicketStatus::Idea).status, "idea");
    assert_eq!(set(TicketStatus::Backlog).status, "backlog");
}

// --- modified_at monotonicity ------------------------------------------------

#[test]
fn modified_at_is_strictly_monotonic_even_within_one_second() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Fast");
    let id = ticket.id.clone();
    let rename = |title: &str| {
        store
            .update_ticket(
                &id,
                &TicketPatch {
                    title: Some(title.to_string()),
                    ..TicketPatch::default()
                },
            )
            .unwrap()
            .1
            .modified_at
    };
    // Three writes inside the same wall-clock second (test runs fast).
    let m1 = ticket.modified_at;
    let m2 = rename("Fast 2");
    let m3 = rename("Fast 3");
    assert!(m1 < m2, "{m1} !< {m2}");
    assert!(m2 < m3, "{m2} !< {m3}");

    // A future-dated modified_at (hand-edited DB) still moves forward:
    // max(now, last + 1s) → last + 1s.
    store
        .conn()
        .execute(
            "UPDATE tickets SET modified_at = '2030-01-01T00:00:00Z' WHERE id = ?1",
            params![id],
        )
        .unwrap();
    assert_eq!(rename("Fast 4"), "2030-01-01T00:00:01Z");
}

// --- soft delete / restore ---------------------------------------------------

#[test]
fn delete_restore_returns_the_exact_prior_state() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Keep me");
    // Give it history so byte-comparison is meaningful.
    let (_, ticket) = store
        .update_ticket(
            &ticket.id,
            &TicketPatch {
                title: Some("Kept".to_string()),
                theme: Some(Some("quality".to_string())),
                release: Some(Some(7)),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    let before = ticket.clone();

    let tombstoned = store.soft_delete_ticket(&before.id).unwrap();
    assert!(tombstoned.deleted_at.is_some());
    // Only deleted_at moved.
    assert_eq!(tombstoned.modified_at, before.modified_at);
    assert_eq!(tombstoned.title, before.title);

    // Double delete and premature restore are errors.
    assert_eq!(
        store.soft_delete_ticket(&before.id).unwrap_err().kind,
        ErrorKind::Invalid
    );
    // Mutating a deleted ticket is refused.
    assert!(store
        .update_ticket(
            &before.id,
            &TicketPatch {
                title: Some("nope".to_string()),
                ..TicketPatch::default()
            }
        )
        .is_err());

    let restored = store.restore_ticket(&before.id).unwrap();
    assert_eq!(restored, before, "restore returns the exact prior state");

    // Restore of a live ticket errors (idempotent-error semantics).
    assert_eq!(
        store.restore_ticket(&before.id).unwrap_err().kind,
        ErrorKind::Invalid
    );
}

// --- list filters (the TCK-0009 surface) --------------------------------------

#[test]
fn list_filters_cover_status_theme_release_open_closed_and_deleted() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();

    let mk = |title: &str, status: TicketStatus, theme: Option<&str>, release: Option<i64>| {
        store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: title.to_string(),
                    status,
                    theme: theme.map(str::to_string),
                    release,
                },
            )
            .unwrap()
    };
    let a = mk("A", TicketStatus::Todo, Some("cli"), Some(1));
    let b = mk("B", TicketStatus::Doing, None, Some(2));
    let c = mk("C", TicketStatus::Done, Some("cli"), Some(2));
    let d = mk("D", TicketStatus::Idea, None, None);
    store.soft_delete_ticket(&d.id).unwrap();
    // TCK-0128: the default order is (created_at, id) — distinct stamps
    // keep creation order independent of the random ids.
    for (index, ticket) in [&a, &b, &c, &d].iter().enumerate() {
        store
            .conn()
            .execute(
                "UPDATE tickets SET created_at = ?1 WHERE id = ?2",
                params![format!("2026-01-0{}T00:00:00Z", index + 1), ticket.id],
            )
            .unwrap();
    }
    let (ia, ib, ic, id) = (a.id.as_str(), b.id.as_str(), c.id.as_str(), d.id.as_str());

    let ids = |filter: &TicketFilter| {
        store
            .list_tickets(filter)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect::<Vec<_>>()
    };
    let filter = |f: fn(&mut TicketFilter)| {
        let mut filter = TicketFilter::default();
        f(&mut filter);
        filter
    };

    // Default: live tickets only, ordered by (created_at, id).
    assert_eq!(ids(&filter(|_| {})), vec![ia, ib, ic]);
    // Deleted visibility: include / only.
    assert_eq!(
        ids(&filter(|f| f.deleted = DeletedFilter::Include)),
        vec![ia, ib, ic, id]
    );
    assert_eq!(ids(&filter(|f| f.deleted = DeletedFilter::Only)), vec![id]);
    // Status filter.
    assert_eq!(
        ids(&filter(|f| f.statuses = vec!["todo".into(), "doing".into()])),
        vec![ia, ib]
    );
    // Theme filter.
    assert_eq!(
        ids(&filter(|f| f.themes = vec!["cli".into()])),
        vec![ia, ic]
    );
    // Release filter.
    assert_eq!(ids(&filter(|f| f.release = Some(2))), vec![ib, ic]);
    // Open / closed groups (SPEC §3), still hiding the deleted idea.
    assert_eq!(ids(&filter(|f| f.open_only = true)), vec![ia, ib]);
    assert_eq!(ids(&filter(|f| f.closed_only = true)), vec![ic]);
    // Combinations AND together.
    assert_eq!(
        ids(&filter(|f| {
            f.closed_only = true;
            f.themes = vec!["cli".into()];
        })),
        vec![ic]
    );
    // Limit applies after ordering.
    assert_eq!(ids(&filter(|f| f.limit = Some(2))), vec![ia, ib]);
    // Deleted tickets match status filters under Include.
    assert_eq!(
        ids(&filter(|f| {
            f.deleted = DeletedFilter::Include;
            f.statuses = vec!["idea".into()];
        })),
        vec![id]
    );
    // No accidental SQL-injection surface: values are bound parameters.
    assert_eq!(
        ids(&filter(|f| f.themes = vec!["cli' OR '1'='1".into()])),
        Vec::<String>::new()
    );
    // Keep the live rows referenced so clippy sees the intent.
    assert_eq!(a.theme.as_deref(), Some("cli"));
    assert_eq!(b.release, Some(2));
    assert_eq!(c.status, "done");
}

// --- counts and derived links --------------------------------------------------

#[test]
fn show_counts_and_links_are_derived() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let one = create(&store, "One");
    let two = create(&store, "Two");
    let conn = store.conn();
    let cases: [(&str, &str, Option<&str>); 3] = [
        ("c-000001", "open", None),
        ("c-000002", "open", Some("2026-08-24T00:00:00Z")),
        ("c-000003", "closed", None),
    ];
    for (cid, status, deleted) in cases {
        conn.execute(
            "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, to_lc, \
             src_text, text, status, deleted_at) VALUES (?1, ?2, '2026-08-24T00:00:00Z', 'desc', \
             'r', 'L1-C1', 'L2-C1', 'q', 'body', ?3, ?4)",
            params![cid, one.id, status, deleted],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO questions (id, ticket, date, status, question) VALUES \
         ('q-000001', ?1, '2026-08-24T00:00:00Z', 'open', 'A or B?')",
        params![one.id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO questions (id, ticket, date, status, question) VALUES \
         ('q-000002', ?1, '2026-08-24T00:00:00Z', 'answered', 'C?')",
        params![one.id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO blocks (blocker, blocked) VALUES (?1, ?2)",
        params![two.id, one.id],
    )
    .unwrap();
    // `related` is stored normalized a < b.
    let (lo, hi) = if one.id < two.id {
        (&one.id, &two.id)
    } else {
        (&two.id, &one.id)
    };
    conn.execute(
        "INSERT INTO related (a, b) VALUES (?1, ?2)",
        params![lo, hi],
    )
    .unwrap();

    let counts = store.ticket_counts(&one.id).unwrap();
    assert_eq!(counts.open_comments, 1, "open, not deleted");
    assert_eq!(counts.open_questions, 1, "answered excluded");
    let counts = store.ticket_counts(&two.id).unwrap();
    assert_eq!(counts.open_comments, 0);
    assert_eq!(counts.open_questions, 0);

    let links = store.ticket_links(&one.id).unwrap();
    assert_eq!(links.blocked_by, vec![two.id.clone()], "derived inverse");
    assert_eq!(links.related, vec![two.id.clone()]);
    assert!(links.blocks.is_empty());
    let links = store.ticket_links(&two.id).unwrap();
    assert_eq!(links.blocks, vec![one.id.clone()]);
    assert!(links.blocked_by.is_empty());
}

// --- purge ---------------------------------------------------------------------

#[test]
fn purge_removes_the_row_and_cascades_dependents() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let one = create(&store, "One");
    let two = create(&store, "Two");
    let conn = store.conn();
    conn.execute(
        "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, to_lc, \
         src_text, text, status) VALUES ('c-000001', ?1, '2026-08-24T00:00:00Z', 'desc', 'r', \
         'L1-C1', 'L2-C1', 'q', 'body', 'open')",
        params![one.id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO questions (id, ticket, date, status, question) VALUES ('q-000001', ?1, \
         '2026-08-24T00:00:00Z', 'open', 'A or B?')",
        params![one.id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO suggestions (question, idx, text, approved) VALUES ('q-000001', 0, 'A', 0)",
        (),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO blocks (blocker, blocked) VALUES (?1, ?2)",
        params![one.id, two.id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO related (a, b) VALUES (?1, ?2)",
        params![one.id, two.id],
    )
    .unwrap();

    let report = store.purge_ticket(&one.id).unwrap();
    assert_eq!(report.id, one.id);
    assert_eq!(report.comments, 1);
    assert_eq!(report.questions, 1);
    assert_eq!(report.suggestions, 1);
    assert_eq!(report.links, 2, "one blocks edge + one related edge");

    let count = |table: &str| -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), (), |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count("tickets"), 1, "the purged row is gone");
    assert_eq!(count("comments"), 0);
    assert_eq!(count("questions"), 0);
    assert_eq!(count("suggestions"), 0, "FK CASCADE from questions");
    assert_eq!(count("blocks"), 0);
    assert_eq!(count("related"), 0);
    assert!(store.get_ticket(&one.id).unwrap().is_none());
    assert!(
        store.get_ticket(&two.id).unwrap().is_some(),
        "survivor intact"
    );
    // Purging a missing ticket: NotFound; the survivor is unaffected.
    assert_eq!(
        store.purge_ticket(&one.id).unwrap_err().kind,
        ErrorKind::NotFound
    );

    // The local sequence never rewinds after a purge.
    assert_eq!(create(&store, "Three").num, 3);
}

#[test]
fn soft_deleted_tickets_can_still_be_purged() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Tombstone");
    store.soft_delete_ticket(&ticket.id).unwrap();
    let report = store.purge_ticket(&ticket.id).unwrap();
    assert_eq!(report.id, ticket.id);
    assert!(store.get_ticket(&ticket.id).unwrap().is_none());
}
