//! TCK-0007 store-level link tests (SPEC §4.4 / the ticket spec's Tests
//! section): sugar equivalence (`blocked-by` ≡ reversed `blocks`, one row),
//! `related` normalization from either direction + duplicate rejection
//! (including reversed arguments), cycle detection (2-cycle, 4-cycle, DAG
//! silence, an edge beside a cycle), the validation matrix (self-link,
//! unknown id, cross-project shortcode, tombstoned endpoints), sugar
//! -direction removal and the missing-edge error, the TCK-0005 invariance
//! (link ops leave ticket rows byte-identical), and purge leaving no
//! dangling edges. Tempdir store per test (CONVENTIONS); no CLI involved.

use rusqlite::params;
use tempfile::tempdir;

use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::store::{LinkKind, NewTicket, Store};

use crate::common;
use common::ids;

/// TCK-0128: every store is seeded with this, so the k-th ticket of every
/// store in a test carries the same hash id (two stores compare equal).
/// This seed's first eight draws happen to ASCEND (`TCK-2sbc` < `TCK-5f11`
/// < …), so the id order the link engine sorts by (related `a < b`, cycle
/// rotation to the smallest id, ascending blocker order) still equals the
/// creation order these tests were written against.
const SEED: u64 = 85107;

thread_local! {
    /// The placeholders `TCK-0001..` ↔ the seeded hash ids.
    static IDS: ids::Ids = ids::Ids::new();
}

/// Rewrite placeholders (`TCK-0001` = the first ticket) to the real ids.
fn t(text: &str) -> String {
    IDS.with(|ids| ids.real(text))
}

/// A tempdir store with `n` tickets `TCK-0001..=TCK-000n` as placeholders
/// (titles `Ticket k`), ids seeded.
fn store_with(n: usize) -> (tempfile::TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap().with_id_seed(SEED);
    for k in 1..=n {
        let ticket = store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: format!("Ticket {k}"),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .unwrap();
        IDS.with(|ids| ids.learn(&ticket.id));
    }
    (dir, store)
}

fn scalar(store: &Store, sql: &str) -> i64 {
    store.conn().query_row(sql, (), |row| row.get(0)).unwrap()
}

// --- sugar equivalence ---------------------------------------------------------

#[test]
fn blocked_by_sugar_inserts_the_reversed_blocks_row() {
    // `A link add blocked-by B` ≡ `B link add blocks A`: one row (B, A),
    // nothing else.
    let (_dir_a, store_a) = store_with(2);
    store_a
        .link_add(&t("TCK-0001"), LinkKind::BlockedBy, &t("TCK-0002"))
        .unwrap();
    let (_dir_b, store_b) = store_with(2);
    store_b
        .link_add(&t("TCK-0002"), LinkKind::Blocks, &t("TCK-0001"))
        .unwrap();

    for store in [&store_a, &store_b] {
        assert_eq!(scalar(store, "SELECT COUNT(*) FROM blocks"), 1);
        assert_eq!(
            scalar(
                store,
                &t("SELECT COUNT(*) FROM blocks WHERE blocker = 'TCK-0002' AND blocked = 'TCK-0001'")
            ),
            1
        );
        assert_eq!(scalar(store, "SELECT COUNT(*) FROM related"), 0);
    }
}

#[test]
fn both_sugar_spellings_return_the_same_link_change() {
    let (_, store_a) = store_with(2);
    let change_a = store_a
        .link_add(&t("TCK-0001"), LinkKind::BlockedBy, &t("TCK-0002"))
        .unwrap();
    let (_, store_b) = store_with(2);
    let change_b = store_b
        .link_add(&t("TCK-0002"), LinkKind::Blocks, &t("TCK-0001"))
        .unwrap();
    assert_eq!(change_a, change_b);
    assert_eq!(change_a.from, t("TCK-0002"));
    assert_eq!(change_a.kind, LinkKind::Blocks);
    assert_eq!(change_a.to, t("TCK-0001"));
    assert_eq!(change_a.cycle, None);
}

// --- related normalization + duplicates ------------------------------------------

#[test]
fn related_normalizes_to_the_lower_id_from_either_direction() {
    let (_, store) = store_with(2);
    // Asked "backwards": 2 related 1 → stored (TCK-0001, TCK-0002).
    let change = store
        .link_add(&t("TCK-0002"), LinkKind::Related, &t("TCK-0001"))
        .unwrap();
    assert_eq!(
        (change.from.as_str(), change.to.as_str()),
        (t("TCK-0001").as_str(), t("TCK-0002").as_str())
    );
    assert_eq!(change.kind, LinkKind::Related);
    assert_eq!(
        scalar(
            &store,
            &t("SELECT COUNT(*) FROM related WHERE a = 'TCK-0001' AND b = 'TCK-0002'")
        ),
        1
    );
    // Both views derive from the one row.
    let links = store.ticket_links(&t("TCK-0001")).unwrap();
    assert_eq!(links.related, vec![t("TCK-0002")]);
    let links = store.ticket_links(&t("TCK-0002")).unwrap();
    assert_eq!(links.related, vec![t("TCK-0001")]);
}

#[test]
fn related_duplicates_are_rejected_including_reversed_arguments() {
    let (_, store) = store_with(2);
    store
        .link_add(&t("TCK-0001"), LinkKind::Related, &t("TCK-0002"))
        .unwrap();
    for (id, other) in [
        (t("TCK-0001").as_str(), t("TCK-0002").as_str()),
        (&t("TCK-0002"), &t("TCK-0001")),
    ] {
        let err = store.link_add(id, LinkKind::Related, other).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Conflict);
        assert!(
            err.message
                .contains(&t("link already exists: TCK-0001 related TCK-0002")),
            "{}",
            err.message
        );
    }
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM related"), 1);
}

#[test]
fn duplicate_blocks_edges_are_conflicts() {
    let (_, store) = store_with(2);
    store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    let err = store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(
        err.message
            .contains(&t("link already exists: TCK-0001 blocks TCK-0002")),
        "{}",
        err.message
    );
    // The reversed edge is a DIFFERENT row (mutual blocking, a 2-cycle),
    // not a duplicate.
    store
        .link_add(&t("TCK-0002"), LinkKind::Blocks, &t("TCK-0001"))
        .unwrap();
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 2);
}

// --- validation matrix -------------------------------------------------------------

#[test]
fn self_links_are_rejected() {
    let (_, store) = store_with(1);
    for kind in [LinkKind::Blocks, LinkKind::BlockedBy, LinkKind::Related] {
        let err = store
            .link_add(&t("TCK-0001"), kind, &t("TCK-0001"))
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(
            err.message
                .contains(&t("cannot link ticket TCK-0001 to itself")),
            "{}",
            err.message
        );
    }
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM related"), 0);
}

#[test]
fn unknown_ids_are_not_found() {
    let (_, store) = store_with(1);
    let err = store
        .link_add("TCK-9999", LinkKind::Blocks, &t("TCK-0001"))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(err.message.contains("TCK-9999"));
    let err = store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, "TCK-9999")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(err.message.contains("TCK-9999"));
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);
}

#[test]
fn cross_project_and_malformed_other_ids_are_invalid() {
    let (_, store) = store_with(1);
    for other in ["PRJ-0002", "OTHER-1", "junk"] {
        let err = store
            .link_add(&t("TCK-0001"), LinkKind::Blocks, other)
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{other}");
        assert!(
            err.message.contains("cannot link across projects"),
            "{other}: {}",
            err.message
        );
        assert!(err.message.contains("TCK"), "{other}: {}", err.message);
    }
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);
}

#[test]
fn tombstoned_endpoints_error_with_the_all_and_restore_hints() {
    let (_, store) = store_with(2);
    store.soft_delete_ticket(&t("TCK-0002")).unwrap();
    // Tombstoned TARGET.
    let err = store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains(&t("cannot link to deleted ticket TCK-0002")),
        "{}",
        err.message
    );
    assert!(
        err.message.contains("`ticket list --all`"),
        "{}",
        err.message
    );
    assert!(
        err.message.contains(&t("`ticket task TCK-0002 restore`")),
        "{}",
        err.message
    );
    // Tombstoned FROM ticket (mutating a tombstone's links is refused too).
    let err = store
        .link_add(&t("TCK-0002"), LinkKind::Blocks, &t("TCK-0001"))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains(&t("cannot link to deleted ticket TCK-0002")),
        "{}",
        err.message
    );
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);
}

// --- cycle detection ----------------------------------------------------------------

#[test]
fn two_cycle_is_permitted_and_reported_in_spec_rotation() {
    let (_, store) = store_with(2);
    let first = store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    assert_eq!(first.cycle, None, "a single edge cannot cycle");
    // Closing edge asked as blocked-by sugar: 1 blocked-by 2 → (2, 1).
    let second = store
        .link_add(&t("TCK-0001"), LinkKind::BlockedBy, &t("TCK-0002"))
        .unwrap();
    assert_eq!(
        second.cycle,
        Some(vec![t("TCK-0001"), t("TCK-0002"), t("TCK-0001")]),
        "rotated to the smallest id — the spec's example shape"
    );
    // Both rows persist: cycles are permitted, never an error.
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 2);
}

#[test]
fn four_cycle_is_detected_and_dags_stay_silent() {
    let (_, store) = store_with(4);
    // Chain 1→2→3→4 (each blocks the next): no cycle at any point.
    for (a, b) in [
        (t("TCK-0001").as_str(), t("TCK-0002").as_str()),
        (&t("TCK-0002"), &t("TCK-0003")),
        (&t("TCK-0003"), &t("TCK-0004")),
    ] {
        assert_eq!(
            store.link_add(a, LinkKind::Blocks, b).unwrap().cycle,
            None,
            "{a} blocks {b} is still a DAG"
        );
    }
    // Closing 4→1 completes TCK-0001 → TCK-0002 → TCK-0003 → TCK-0004 → TCK-0001.
    let closing = store
        .link_add(&t("TCK-0004"), LinkKind::Blocks, &t("TCK-0001"))
        .unwrap();
    assert_eq!(
        closing.cycle,
        Some(vec![
            t("TCK-0001"),
            t("TCK-0002"),
            t("TCK-0003"),
            t("TCK-0004"),
            t("TCK-0001")
        ])
    );
}

#[test]
fn an_edge_beside_an_existing_cycle_stays_silent() {
    // A pre-existing 2-cycle elsewhere must not warn on an unrelated add:
    // only cycles closed BY the new edge are reported.
    let (_, store) = store_with(3);
    store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    store
        .link_add(&t("TCK-0002"), LinkKind::Blocks, &t("TCK-0001"))
        .unwrap();
    let beside = store
        .link_add(&t("TCK-0003"), LinkKind::Blocks, &t("TCK-0001"))
        .unwrap();
    assert_eq!(beside.cycle, None);
    // Related edges never cycle.
    let related = store
        .link_add(&t("TCK-0001"), LinkKind::Related, &t("TCK-0003"))
        .unwrap();
    assert_eq!(related.cycle, None);
}

#[test]
fn links_queries_terminate_on_a_cyclic_graph() {
    let (_, store) = store_with(4);
    for (a, b) in [
        (t("TCK-0001").as_str(), t("TCK-0002").as_str()),
        (&t("TCK-0002"), &t("TCK-0003")),
        (&t("TCK-0003"), &t("TCK-0004")),
        (&t("TCK-0004"), &t("TCK-0001")),
    ] {
        store.link_add(a, LinkKind::Blocks, b).unwrap();
    }
    store
        .link_add(&t("TCK-0001"), LinkKind::Related, &t("TCK-0003"))
        .unwrap();
    for k in 1..=4 {
        let id = t(&format!("TCK-{k:04}"));
        let links = store.ticket_links(&id).unwrap();
        let entries = store.ticket_link_entries(&id).unwrap();
        assert_eq!(links.blocks.len(), entries.blocks.len());
        assert_eq!(links.blocked_by.len(), entries.blocked_by.len());
        assert_eq!(links.related.len(), entries.related.len());
    }
    // One node's derived views, exactly.
    let links = store.ticket_links(&t("TCK-0002")).unwrap();
    assert_eq!(links.blocks, vec![t("TCK-0003")]);
    assert_eq!(links.blocked_by, vec![t("TCK-0001")]);
    assert!(links.related.is_empty());
}

#[test]
fn link_entries_carry_inline_titles() {
    let (_, store) = store_with(3);
    store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0003"))
        .unwrap();
    store
        .link_add(&t("TCK-0002"), LinkKind::Related, &t("TCK-0003"))
        .unwrap();
    let entries = store.ticket_link_entries(&t("TCK-0003")).unwrap();
    assert_eq!(entries.blocked_by.len(), 1);
    assert_eq!(entries.blocked_by[0].id, t("TCK-0001"));
    assert_eq!(entries.blocked_by[0].title, "Ticket 1");
    assert_eq!(entries.related.len(), 1);
    assert_eq!(entries.related[0].id, t("TCK-0002"));
    assert_eq!(entries.related[0].title, "Ticket 2");
    assert!(entries.blocks.is_empty());
}

// --- removal ---------------------------------------------------------------------

#[test]
fn remove_finds_the_stored_edge_from_the_sugar_direction() {
    let (_, store) = store_with(2);
    // Stored row is (TCK-0001, TCK-0002) whichever way it was added.
    store
        .link_add(&t("TCK-0002"), LinkKind::BlockedBy, &t("TCK-0001"))
        .unwrap();
    // Removing via the sugar direction on the other ticket finds it.
    let change = store
        .link_remove(&t("TCK-0002"), LinkKind::BlockedBy, &t("TCK-0001"))
        .unwrap();
    assert_eq!(
        (change.from.as_str(), change.to.as_str()),
        (t("TCK-0001").as_str(), t("TCK-0002").as_str())
    );
    assert_eq!(change.kind, LinkKind::Blocks);
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);

    // And the plain direction on the owning ticket too.
    store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    store
        .link_remove(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);
}

#[test]
fn related_removal_normalizes_before_looking_up() {
    let (_, store) = store_with(2);
    store
        .link_add(&t("TCK-0001"), LinkKind::Related, &t("TCK-0002"))
        .unwrap();
    store
        .link_remove(&t("TCK-0002"), LinkKind::Related, &t("TCK-0001"))
        .unwrap();
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM related"), 0);
}

#[test]
fn removing_a_missing_edge_errors_naming_it() {
    let (_, store) = store_with(3);
    for (id, kind, other, phrase) in [
        (
            &t("TCK-0001"),
            LinkKind::Blocks,
            &t("TCK-0002"),
            &t("TCK-0001 blocks TCK-0002"),
        ),
        (
            &t("TCK-0001"),
            LinkKind::BlockedBy,
            &t("TCK-0002"),
            &t("TCK-0001 blocked-by TCK-0002"),
        ),
        (
            &t("TCK-0002"),
            LinkKind::Related,
            &t("TCK-0003"),
            &t("TCK-0002 related TCK-0003"),
        ),
    ] {
        let err = store.link_remove(id, kind, other).unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotFound);
        assert!(
            err.message.contains(&format!("no such link: {phrase}")),
            "{}",
            err.message
        );
    }
    // Unknown from-id is NotFound as well.
    let err = store
        .link_remove("TCK-9999", LinkKind::Blocks, &t("TCK-0001"))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn tombstoned_tickets_may_have_links_removed() {
    // Removal is cleanup, not linking: the spec's tombstone guard covers
    // ADDs. (Choice logged in the TCK-0007 journal.)
    let (_, store) = store_with(2);
    store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    store.soft_delete_ticket(&t("TCK-0002")).unwrap();
    store
        .link_remove(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);
}

// --- invariance (TCK-0005) ----------------------------------------------------------

#[test]
fn link_add_and_remove_leave_ticket_rows_byte_identical() {
    let (_, store) = store_with(3);
    let before: Vec<_> = (1..=3)
        .map(|k| {
            store
                .get_ticket(&t(&format!("TCK-{k:04}")))
                .unwrap()
                .unwrap()
        })
        .collect();

    store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    store
        .link_add(&t("TCK-0001"), LinkKind::Related, &t("TCK-0003"))
        .unwrap();
    let mid: Vec<_> = (1..=3)
        .map(|k| {
            store
                .get_ticket(&t(&format!("TCK-{k:04}")))
                .unwrap()
                .unwrap()
        })
        .collect();
    assert_eq!(mid, before, "link adds never touch the ticket row");

    store
        .link_remove(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    store
        .link_remove(&t("TCK-0001"), LinkKind::Related, &t("TCK-0003"))
        .unwrap();
    let after: Vec<_> = (1..=3)
        .map(|k| {
            store
                .get_ticket(&t(&format!("TCK-{k:04}")))
                .unwrap()
                .unwrap()
        })
        .collect();
    assert_eq!(after, before, "link removes never touch the ticket row");
}

// --- purge cascades ------------------------------------------------------------------

#[test]
fn purge_removes_every_edge_of_the_ticket_and_only_those() {
    let (_, store) = store_with(4);
    // Edges touching TCK-0002: blocks both directions + related.
    store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    store
        .link_add(&t("TCK-0002"), LinkKind::Blocks, &t("TCK-0003"))
        .unwrap();
    store
        .link_add(&t("TCK-0002"), LinkKind::Related, &t("TCK-0004"))
        .unwrap();
    // An edge that must survive.
    store
        .link_add(&t("TCK-0003"), LinkKind::Related, &t("TCK-0004"))
        .unwrap();

    let report = store.purge_ticket(&t("TCK-0002")).unwrap();
    assert_eq!(report.links, 3, "blocks×2 + related×1");
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM related"), 1);
    let survivor = store.ticket_links(&t("TCK-0003")).unwrap();
    assert_eq!(survivor.related, vec![t("TCK-0004")]);
    // No dangling references from either side.
    let dangling = scalar(
        &store,
        "SELECT COUNT(*) FROM blocks b LEFT JOIN tickets t1 ON t1.id = b.blocker \
         LEFT JOIN tickets t2 ON t2.id = b.blocked WHERE t1.id IS NULL OR t2.id IS NULL",
    ) + scalar(
        &store,
        "SELECT COUNT(*) FROM related r LEFT JOIN tickets t1 ON t1.id = r.a \
         LEFT JOIN tickets t2 ON t2.id = r.b WHERE t1.id IS NULL OR t2.id IS NULL",
    );
    assert_eq!(dangling, 0);
}

// --- blocked chain (TCK-0028) ---------------------------------------------------------

#[test]
fn blocked_chain_walks_the_transitive_path_and_empty_when_unblocked() {
    // 4-deep: TCK-0004 ← TCK-0003 ← TCK-0002 ← TCK-0001 (each blocked by
    // the next); the chain line's exact fixture shape.
    let (_, store) = store_with(5);
    for (blocked, blocker) in [
        (&t("TCK-0004"), &t("TCK-0003")),
        (&t("TCK-0003"), &t("TCK-0002")),
        (&t("TCK-0002"), &t("TCK-0001")),
    ] {
        store
            .link_add(blocked, LinkKind::BlockedBy, blocker)
            .unwrap();
    }
    assert_eq!(
        store.ticket_blocked_chain(&t("TCK-0004")).unwrap(),
        [t("TCK-0003"), t("TCK-0002"), t("TCK-0001")],
        "direct blocker first, terminal root last"
    );
    // Mid-chain starts walk their own suffix.
    assert_eq!(
        store.ticket_blocked_chain(&t("TCK-0003")).unwrap(),
        [t("TCK-0002"), t("TCK-0001")]
    );
    // The root's own chain is empty, as is any unrelated ticket's.
    assert!(store
        .ticket_blocked_chain(&t("TCK-0001"))
        .unwrap()
        .is_empty());
    assert!(store
        .ticket_blocked_chain(&t("TCK-0005"))
        .unwrap()
        .is_empty());
}

#[test]
fn blocked_chain_follows_the_first_blocker_in_ascending_order() {
    // Two direct blockers: the deterministic first-found path takes the
    // ASCENDING id first (the `reaches` neighbor-order rule).
    let (_, store) = store_with(4);
    store
        .link_add(&t("TCK-0001"), LinkKind::BlockedBy, &t("TCK-0003"))
        .unwrap();
    store
        .link_add(&t("TCK-0001"), LinkKind::BlockedBy, &t("TCK-0002"))
        .unwrap();
    store
        .link_add(&t("TCK-0002"), LinkKind::BlockedBy, &t("TCK-0004"))
        .unwrap();
    assert_eq!(
        store.ticket_blocked_chain(&t("TCK-0001")).unwrap(),
        [t("TCK-0002"), t("TCK-0004")],
        "TCK-0002 sorts before TCK-0003 and its subtree wins"
    );
}

#[test]
fn blocked_chain_terminates_on_cycles_without_looping() {
    // A cycle above the ticket: the DFS stops at the first node whose
    // blockers are all visited — bounded, like the TCK-0007 traversal.
    let (_, store) = store_with(3);
    store
        .link_add(&t("TCK-0001"), LinkKind::BlockedBy, &t("TCK-0002"))
        .unwrap();
    store
        .link_add(&t("TCK-0002"), LinkKind::Blocks, &t("TCK-0003"))
        .unwrap();
    store
        .link_add(&t("TCK-0003"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    assert_eq!(
        store.ticket_blocked_chain(&t("TCK-0001")).unwrap(),
        [t("TCK-0002"), t("TCK-0003")],
        "the 2-cycle ends the path at its last first-seen member"
    );
    // Fully cyclic ask: the ask ticket itself guards the return edge.
    store
        .link_add(&t("TCK-0001"), LinkKind::Blocks, &t("TCK-0002"))
        .unwrap();
    assert_eq!(
        store.ticket_blocked_chain(&t("TCK-0001")).unwrap(),
        [t("TCK-0002"), t("TCK-0003")],
        "the edge back to the ask ticket is already visited"
    );
}

#[test]
fn blocked_chain_ignores_related_edges_and_survives_tombstones() {
    let (_, store) = store_with(4);
    store
        .link_add(&t("TCK-0001"), LinkKind::Related, &t("TCK-0004"))
        .unwrap();
    assert!(
        store
            .ticket_blocked_chain(&t("TCK-0001"))
            .unwrap()
            .is_empty(),
        "related edges are not blockers"
    );
    store
        .link_add(&t("TCK-0001"), LinkKind::BlockedBy, &t("TCK-0002"))
        .unwrap();
    store.soft_delete_ticket(&t("TCK-0002")).unwrap();
    assert_eq!(
        store.ticket_blocked_chain(&t("TCK-0001")).unwrap(),
        [t("TCK-0002")],
        "soft delete keeps links (TCK-0004): the chain still names the tombstone"
    );
}

#[test]
fn blocked_chain_requires_an_existing_ticket() {
    let (_, store) = store_with(1);
    let err = store.ticket_blocked_chain("TCK-9999").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn blocked_chain_walks_a_5000_deep_chain_without_recursion() {
    // Regression (TCK-0028 Run 3, F1): the descent used to recurse one
    // frame per chain link and overflowed the tokio worker's 2 MB stack at
    // ~1450 links — aborting the whole `ticket serve` process on a plain
    // chain GET. The walk is iterative now, so ANY constructible chain
    // resolves; this pins a depth ~3.5x past the old abort point plus the
    // full path's correctness (direct blocker first … terminal root last).
    const DEPTH: usize = 5000;
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    // Bulk-build the world in ONE transaction (not 5000 API calls):
    // TCK-0001 is the terminal root, every TCK-000K (K >= 2) is blocked by
    // its predecessor — 5000 tickets, 4999 edges.
    let conn = store.conn();
    conn.execute("BEGIN IMMEDIATE", ()).unwrap();
    {
        let mut tickets = conn
            .prepare(
                "INSERT INTO tickets (id, num, title, status, theme, release, created_at, \
                 modified_at, closed_at, desc_hash, spec_hash, revision, description, spec, \
                 deleted_at) VALUES (?1, ?2, ?3, 'todo', NULL, NULL, '2026-08-24T00:00:00Z', \
                 '2026-08-24T00:00:00Z', NULL, 'd', 's', 'r', '', '', NULL)",
            )
            .unwrap();
        let mut edges = conn
            .prepare("INSERT INTO blocks (blocker, blocked) VALUES (?1, ?2)")
            .unwrap();
        for k in 1..=DEPTH {
            let id = format!("TCK-{k:04}");
            tickets
                .execute(params![id, k as i64, format!("Deep {k}")])
                .unwrap();
            if k > 1 {
                edges
                    .execute(params![format!("TCK-{:04}", k - 1), id])
                    .unwrap();
            }
        }
    }
    conn.execute("COMMIT", ()).unwrap();

    let chain = store
        .ticket_blocked_chain(&format!("TCK-{DEPTH:04}"))
        .unwrap();
    let expected: Vec<String> = (1..DEPTH).rev().map(|k| format!("TCK-{k:04}")).collect();
    assert_eq!(chain.len(), DEPTH - 1, "the full path, nothing truncated");
    assert_eq!(chain, expected, "direct blocker first, terminal root last");

    // The cycle-closing add over the same deep world: `link_add` runs the
    // TCK-0007 cycle DFS (`reaches`) from the chain's head down every hop —
    // the recursive form overflowed the tokio worker's stack HERE too
    // (found while verifying F1; same defect class, same file). It must
    // detect the cycle and return the rotated path, not abort.
    let change = store
        .link_add("TCK-0002", LinkKind::BlockedBy, &format!("TCK-{DEPTH:04}"))
        .unwrap();
    let cycle = change.cycle.expect("the add closes the deep cycle");
    assert_eq!(cycle.first(), Some(&"TCK-0002".to_string()));
    assert_eq!(cycle.last(), Some(&"TCK-0002".to_string()));
    assert_eq!(
        cycle.len(),
        DEPTH,
        "the whole ring (2..=5000 plus the closing 2)"
    );
    assert!(
        cycle.windows(2).all(|pair| {
            let a: u64 = pair[0].trim_start_matches("TCK-").parse().unwrap();
            let b: u64 = pair[1].trim_start_matches("TCK-").parse().unwrap();
            b == a + 1 || (a == DEPTH as u64 && b == 2)
        }),
        "the ring walks every consecutive hop and closes back to its smallest id"
    );
}

// --- parent family order ------------------------------------------------------

/// TCK-xbp7: children created in the same second come out in id order —
/// the `(created_at, id)` tie-break of `children_of` (SPEC §4.4). The
/// rows are inserted with one literal `created_at`, largest id first, so
/// neither the clock nor insertion order can produce the expected order.
#[test]
fn same_second_children_list_in_id_order() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    for (num, id) in [
        (1, "TCK-aaaa"),
        (2, "TCK-zzzz"),
        (3, "TCK-mmmm"),
        (4, "TCK-bbbb"),
    ] {
        store
            .conn()
            .execute(
                "INSERT INTO tickets (id, num, title, status, theme, release, created_at, \
                 modified_at, closed_at, desc_hash, spec_hash, revision, description, spec, \
                 deleted_at) VALUES (?1, ?2, ?1, 'todo', NULL, NULL, '2026-08-24T00:00:00Z', \
                 '2026-08-24T00:00:00Z', NULL, 'd', 's', 'r', '', '', NULL)",
                params![id, num],
            )
            .unwrap();
    }
    for child in ["TCK-zzzz", "TCK-mmmm", "TCK-bbbb"] {
        store.parent_set(child, "TCK-aaaa").unwrap();
    }
    let family = store.parent_family("TCK-aaaa").unwrap().unwrap();
    let children: Vec<&str> = family.children.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(children, ["TCK-bbbb", "TCK-mmmm", "TCK-zzzz"]);
}
