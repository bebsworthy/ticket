//! TCK-0128: the store-backed allocation built on the id rules — letters
//! only (TCK-xm9z), seeded determinism and the collision retry. The
//! pure rules (suffix length, canonical case, shapes, the directory-name
//! parse matrix) are unit tests in `src/ids.rs`.

use std::collections::HashSet;

use tempfile::tempdir;
use ticket::ids::{draw_suffix, is_hash_id, is_hash_suffix, splitmix64, LETTERS};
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

/// TCK-xm9z: new ids are letters only, so never the all-digit legacy shape.
#[test]
fn the_allocator_issues_letters_only() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap().with_id_seed(42);
    let mut seen = HashSet::new();
    for i in 1..=1000 {
        let id = store
            .create_ticket("TST", input(&format!("t{i}")))
            .unwrap()
            .id;
        assert!(is_hash_id("TST", &id), "{id}");
        let suffix = id.strip_prefix("TST-").unwrap();
        assert!(suffix.bytes().all(|b| LETTERS.contains(&b)), "{id}");
        // 1000 ids: four letters, then five from the 343rd.
        assert_eq!(suffix.len(), if i <= 342 { 4 } else { 5 }, "{i}: {id}");
        assert!(seen.insert(id));
    }
}

/// TCK-xm9z is about tickets: the raw draw of comment, question and asset
/// ids keeps the whole alphabet, ~ (10/32)^4 ≈ 1% of 4 characters all digits.
#[test]
fn raw_base32_draws_hit_digits_rarely() {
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
