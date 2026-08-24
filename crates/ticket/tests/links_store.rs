//! TCK-0007 store-level link tests (SPEC §4.4 / the ticket spec's Tests
//! section): sugar equivalence (`blocked-by` ≡ reversed `blocks`, one row),
//! `related` normalization from either direction + duplicate rejection
//! (including reversed arguments), cycle detection (2-cycle, 4-cycle, DAG
//! silence, an edge beside a cycle), the validation matrix (self-link,
//! unknown id, cross-project shortcode, tombstoned endpoints), sugar
//! -direction removal and the missing-edge error, the TCK-0005 invariance
//! (link ops leave ticket rows byte-identical), and purge leaving no
//! dangling edges. Tempdir store per test (CONVENTIONS); no CLI involved.

use tempfile::tempdir;

use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::store::{LinkKind, NewTicket, Store};

/// A tempdir store with `n` tickets `TCK-0001..=TCK-000n` (titles
/// `Ticket k`).
fn store_with(n: usize) -> (tempfile::TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    for k in 1..=n {
        store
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
        .link_add("TCK-0001", LinkKind::BlockedBy, "TCK-0002")
        .unwrap();
    let (_dir_b, store_b) = store_with(2);
    store_b
        .link_add("TCK-0002", LinkKind::Blocks, "TCK-0001")
        .unwrap();

    for store in [&store_a, &store_b] {
        assert_eq!(scalar(store, "SELECT COUNT(*) FROM blocks"), 1);
        assert_eq!(
            scalar(
                store,
                "SELECT COUNT(*) FROM blocks WHERE blocker = 'TCK-0002' AND blocked = 'TCK-0001'"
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
        .link_add("TCK-0001", LinkKind::BlockedBy, "TCK-0002")
        .unwrap();
    let (_, store_b) = store_with(2);
    let change_b = store_b
        .link_add("TCK-0002", LinkKind::Blocks, "TCK-0001")
        .unwrap();
    assert_eq!(change_a, change_b);
    assert_eq!(change_a.from, "TCK-0002");
    assert_eq!(change_a.kind, LinkKind::Blocks);
    assert_eq!(change_a.to, "TCK-0001");
    assert_eq!(change_a.cycle, None);
}

// --- related normalization + duplicates ------------------------------------------

#[test]
fn related_normalizes_to_the_lower_id_from_either_direction() {
    let (_, store) = store_with(2);
    // Asked "backwards": 2 related 1 → stored (TCK-0001, TCK-0002).
    let change = store
        .link_add("TCK-0002", LinkKind::Related, "TCK-0001")
        .unwrap();
    assert_eq!(
        (change.from.as_str(), change.to.as_str()),
        ("TCK-0001", "TCK-0002")
    );
    assert_eq!(change.kind, LinkKind::Related);
    assert_eq!(
        scalar(
            &store,
            "SELECT COUNT(*) FROM related WHERE a = 'TCK-0001' AND b = 'TCK-0002'"
        ),
        1
    );
    // Both views derive from the one row.
    let links = store.ticket_links("TCK-0001").unwrap();
    assert_eq!(links.related, vec!["TCK-0002".to_string()]);
    let links = store.ticket_links("TCK-0002").unwrap();
    assert_eq!(links.related, vec!["TCK-0001".to_string()]);
}

#[test]
fn related_duplicates_are_rejected_including_reversed_arguments() {
    let (_, store) = store_with(2);
    store
        .link_add("TCK-0001", LinkKind::Related, "TCK-0002")
        .unwrap();
    for (id, other) in [("TCK-0001", "TCK-0002"), ("TCK-0002", "TCK-0001")] {
        let err = store.link_add(id, LinkKind::Related, other).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Conflict);
        assert!(
            err.message
                .contains("link already exists: TCK-0001 related TCK-0002"),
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
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    let err = store
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(
        err.message
            .contains("link already exists: TCK-0001 blocks TCK-0002"),
        "{}",
        err.message
    );
    // The reversed edge is a DIFFERENT row (mutual blocking, a 2-cycle),
    // not a duplicate.
    store
        .link_add("TCK-0002", LinkKind::Blocks, "TCK-0001")
        .unwrap();
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 2);
}

// --- validation matrix -------------------------------------------------------------

#[test]
fn self_links_are_rejected() {
    let (_, store) = store_with(1);
    for kind in [LinkKind::Blocks, LinkKind::BlockedBy, LinkKind::Related] {
        let err = store.link_add("TCK-0001", kind, "TCK-0001").unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(
            err.message
                .contains("cannot link ticket TCK-0001 to itself"),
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
        .link_add("TCK-9999", LinkKind::Blocks, "TCK-0001")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(err.message.contains("TCK-9999"));
    let err = store
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-9999")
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
            .link_add("TCK-0001", LinkKind::Blocks, other)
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
    store.soft_delete_ticket("TCK-0002").unwrap();
    // Tombstoned TARGET.
    let err = store
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains("cannot link to deleted ticket TCK-0002"),
        "{}",
        err.message
    );
    assert!(
        err.message.contains("`ticket list --all`"),
        "{}",
        err.message
    );
    assert!(
        err.message.contains("`ticket task TCK-0002 restore`"),
        "{}",
        err.message
    );
    // Tombstoned FROM ticket (mutating a tombstone's links is refused too).
    let err = store
        .link_add("TCK-0002", LinkKind::Blocks, "TCK-0001")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains("cannot link to deleted ticket TCK-0002"),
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
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    assert_eq!(first.cycle, None, "a single edge cannot cycle");
    // Closing edge asked as blocked-by sugar: 1 blocked-by 2 → (2, 1).
    let second = store
        .link_add("TCK-0001", LinkKind::BlockedBy, "TCK-0002")
        .unwrap();
    assert_eq!(
        second.cycle,
        Some(vec![
            "TCK-0001".to_string(),
            "TCK-0002".to_string(),
            "TCK-0001".to_string()
        ]),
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
        ("TCK-0001", "TCK-0002"),
        ("TCK-0002", "TCK-0003"),
        ("TCK-0003", "TCK-0004"),
    ] {
        assert_eq!(
            store.link_add(a, LinkKind::Blocks, b).unwrap().cycle,
            None,
            "{a} blocks {b} is still a DAG"
        );
    }
    // Closing 4→1 completes TCK-0001 → TCK-0002 → TCK-0003 → TCK-0004 → TCK-0001.
    let closing = store
        .link_add("TCK-0004", LinkKind::Blocks, "TCK-0001")
        .unwrap();
    assert_eq!(
        closing.cycle,
        Some(vec![
            "TCK-0001".to_string(),
            "TCK-0002".to_string(),
            "TCK-0003".to_string(),
            "TCK-0004".to_string(),
            "TCK-0001".to_string()
        ])
    );
}

#[test]
fn an_edge_beside_an_existing_cycle_stays_silent() {
    // A pre-existing 2-cycle elsewhere must not warn on an unrelated add:
    // only cycles closed BY the new edge are reported.
    let (_, store) = store_with(3);
    store
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    store
        .link_add("TCK-0002", LinkKind::Blocks, "TCK-0001")
        .unwrap();
    let beside = store
        .link_add("TCK-0003", LinkKind::Blocks, "TCK-0001")
        .unwrap();
    assert_eq!(beside.cycle, None);
    // Related edges never cycle.
    let related = store
        .link_add("TCK-0001", LinkKind::Related, "TCK-0003")
        .unwrap();
    assert_eq!(related.cycle, None);
}

#[test]
fn links_queries_terminate_on_a_cyclic_graph() {
    let (_, store) = store_with(4);
    for (a, b) in [
        ("TCK-0001", "TCK-0002"),
        ("TCK-0002", "TCK-0003"),
        ("TCK-0003", "TCK-0004"),
        ("TCK-0004", "TCK-0001"),
    ] {
        store.link_add(a, LinkKind::Blocks, b).unwrap();
    }
    store
        .link_add("TCK-0001", LinkKind::Related, "TCK-0003")
        .unwrap();
    for k in 1..=4 {
        let id = format!("TCK-{k:04}");
        let links = store.ticket_links(&id).unwrap();
        let entries = store.ticket_link_entries(&id).unwrap();
        assert_eq!(links.blocks.len(), entries.blocks.len());
        assert_eq!(links.blocked_by.len(), entries.blocked_by.len());
        assert_eq!(links.related.len(), entries.related.len());
    }
    // One node's derived views, exactly.
    let links = store.ticket_links("TCK-0002").unwrap();
    assert_eq!(links.blocks, vec!["TCK-0003".to_string()]);
    assert_eq!(links.blocked_by, vec!["TCK-0001".to_string()]);
    assert!(links.related.is_empty());
}

#[test]
fn link_entries_carry_inline_titles() {
    let (_, store) = store_with(3);
    store
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0003")
        .unwrap();
    store
        .link_add("TCK-0002", LinkKind::Related, "TCK-0003")
        .unwrap();
    let entries = store.ticket_link_entries("TCK-0003").unwrap();
    assert_eq!(entries.blocked_by.len(), 1);
    assert_eq!(entries.blocked_by[0].id, "TCK-0001");
    assert_eq!(entries.blocked_by[0].title, "Ticket 1");
    assert_eq!(entries.related.len(), 1);
    assert_eq!(entries.related[0].id, "TCK-0002");
    assert_eq!(entries.related[0].title, "Ticket 2");
    assert!(entries.blocks.is_empty());
}

// --- removal ---------------------------------------------------------------------

#[test]
fn remove_finds_the_stored_edge_from_the_sugar_direction() {
    let (_, store) = store_with(2);
    // Stored row is (TCK-0001, TCK-0002) whichever way it was added.
    store
        .link_add("TCK-0002", LinkKind::BlockedBy, "TCK-0001")
        .unwrap();
    // Removing via the sugar direction on the other ticket finds it.
    let change = store
        .link_remove("TCK-0002", LinkKind::BlockedBy, "TCK-0001")
        .unwrap();
    assert_eq!(
        (change.from.as_str(), change.to.as_str()),
        ("TCK-0001", "TCK-0002")
    );
    assert_eq!(change.kind, LinkKind::Blocks);
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);

    // And the plain direction on the owning ticket too.
    store
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    store
        .link_remove("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);
}

#[test]
fn related_removal_normalizes_before_looking_up() {
    let (_, store) = store_with(2);
    store
        .link_add("TCK-0001", LinkKind::Related, "TCK-0002")
        .unwrap();
    store
        .link_remove("TCK-0002", LinkKind::Related, "TCK-0001")
        .unwrap();
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM related"), 0);
}

#[test]
fn removing_a_missing_edge_errors_naming_it() {
    let (_, store) = store_with(3);
    for (id, kind, other, phrase) in [
        (
            "TCK-0001",
            LinkKind::Blocks,
            "TCK-0002",
            "TCK-0001 blocks TCK-0002",
        ),
        (
            "TCK-0001",
            LinkKind::BlockedBy,
            "TCK-0002",
            "TCK-0001 blocked-by TCK-0002",
        ),
        (
            "TCK-0002",
            LinkKind::Related,
            "TCK-0003",
            "TCK-0002 related TCK-0003",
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
        .link_remove("TCK-9999", LinkKind::Blocks, "TCK-0001")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn tombstoned_tickets_may_have_links_removed() {
    // Removal is cleanup, not linking: the spec's tombstone guard covers
    // ADDs. (Choice logged in the TCK-0007 journal.)
    let (_, store) = store_with(2);
    store
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    store.soft_delete_ticket("TCK-0002").unwrap();
    store
        .link_remove("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);
}

// --- invariance (TCK-0005) ----------------------------------------------------------

#[test]
fn link_add_and_remove_leave_ticket_rows_byte_identical() {
    let (_, store) = store_with(3);
    let before: Vec<_> = (1..=3)
        .map(|k| store.get_ticket(&format!("TCK-{k:04}")).unwrap().unwrap())
        .collect();

    store
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    store
        .link_add("TCK-0001", LinkKind::Related, "TCK-0003")
        .unwrap();
    let mid: Vec<_> = (1..=3)
        .map(|k| store.get_ticket(&format!("TCK-{k:04}")).unwrap().unwrap())
        .collect();
    assert_eq!(mid, before, "link adds never touch the ticket row");

    store
        .link_remove("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    store
        .link_remove("TCK-0001", LinkKind::Related, "TCK-0003")
        .unwrap();
    let after: Vec<_> = (1..=3)
        .map(|k| store.get_ticket(&format!("TCK-{k:04}")).unwrap().unwrap())
        .collect();
    assert_eq!(after, before, "link removes never touch the ticket row");
}

// --- purge cascades ------------------------------------------------------------------

#[test]
fn purge_removes_every_edge_of_the_ticket_and_only_those() {
    let (_, store) = store_with(4);
    // Edges touching TCK-0002: blocks both directions + related.
    store
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    store
        .link_add("TCK-0002", LinkKind::Blocks, "TCK-0003")
        .unwrap();
    store
        .link_add("TCK-0002", LinkKind::Related, "TCK-0004")
        .unwrap();
    // An edge that must survive.
    store
        .link_add("TCK-0003", LinkKind::Related, "TCK-0004")
        .unwrap();

    let report = store.purge_ticket("TCK-0002").unwrap();
    assert_eq!(report.links, 3, "blocks×2 + related×1");
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM blocks"), 0);
    assert_eq!(scalar(&store, "SELECT COUNT(*) FROM related"), 1);
    let survivor = store.ticket_links("TCK-0003").unwrap();
    assert_eq!(survivor.related, vec!["TCK-0004".to_string()]);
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
