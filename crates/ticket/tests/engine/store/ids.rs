//! TCK-0128: the store-backed allocation built on the id rules — the
//! all-digit reservation, seeded determinism and the collision retry. The
//! pure rules (suffix length, canonical case, shapes, the directory-name
//! parse matrix) are unit tests in `src/ids.rs`.

use std::collections::HashSet;

use tempfile::tempdir;
use ticket::ids::{draw_suffix, is_hash_id, is_hash_suffix, is_legacy_id, splitmix64};
use ticket::model::TicketStatus;
use ticket::store::{NewTicket, Store};

fn input(title: &str) -> NewTicket {
    NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: None,
        release: None,
    }
}

#[test]
fn raw_draws_hit_digits_rarely_and_the_allocator_never_issues_them() {
    // The pure draw: ~ (10/32)^4 ≈ 1% of 4-char draws are all digits.
    let mut state = 42u64;
    let mut digits = 0usize;
    for _ in 0..100_000 {
        state = splitmix64(state);
        let suffix = draw_suffix(state, 4);
        assert_eq!(suffix.len(), 4);
        if suffix.bytes().all(|b| b.is_ascii_digit()) {
            digits += 1;
        } else {
            assert!(is_hash_suffix(&suffix), "{suffix}");
        }
    }
    assert!(
        (500..1500).contains(&digits),
        "~1% all-digit raw draws, got {digits}"
    );

    // The allocator rejects every one of them.
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap().with_id_seed(42);
    let mut seen = HashSet::new();
    for i in 0..1000 {
        let id = store
            .create_ticket("TST", input(&format!("t{i}")))
            .unwrap()
            .id;
        assert!(is_hash_id("TST", &id), "{id}");
        assert!(!is_legacy_id("TST", &id), "{id}");
        assert!(seen.insert(id));
    }
}

#[test]
fn seeded_allocation_is_deterministic_and_unseeded_is_not_pinned() {
    let draw = |seed| {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap().with_id_seed(seed);
        (0..5)
            .map(|i| {
                store
                    .create_ticket("TST", input(&format!("t{i}")))
                    .unwrap()
                    .id
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(draw(7), draw(7));
    assert_ne!(draw(7), draw(8));
    // The local sequence still counts 1.. regardless of the ids.
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let nums: Vec<i64> = (0..3)
        .map(|i| {
            store
                .create_ticket("TST", input(&format!("u{i}")))
                .unwrap()
                .num
        })
        .collect();
    assert_eq!(nums, vec![1, 2, 3]);
}

#[test]
fn a_colliding_draw_is_redrawn() {
    // Learn seed 11's first draw, then plant a row with that id: the next
    // seeded allocation must skip it.
    let probe_dir = tempdir().unwrap();
    let first = Store::open(probe_dir.path())
        .unwrap()
        .with_id_seed(11)
        .create_ticket("TST", input("probe"))
        .unwrap()
        .id;
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let planted = store.create_ticket("TST", input("planted")).unwrap().id;
    store
        .conn()
        .execute(
            "UPDATE tickets SET id = ?1 WHERE id = ?2",
            rusqlite::params![first, planted],
        )
        .unwrap();
    store.set_id_seed(11);
    let next = store.create_ticket("TST", input("next")).unwrap().id;
    assert_ne!(next, first);
    assert!(is_hash_id("TST", &next));
}
