//! TCK-0128: the id rules (`ticket::ids`) and the allocation built on
//! them — suffix length thresholds, the all-digit reservation, canonical
//! case, the directory-name parse matrix, seeded determinism and the
//! collision retry.

use std::collections::HashSet;

use tempfile::tempdir;
use ticket::ids::{
    canonical, dir_id, dir_id_any, draw_suffix, is_hash_id, is_hash_suffix, is_legacy_id,
    looks_like_id, splitmix64, suffix_len,
};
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
fn suffix_length_follows_the_birthday_bound() {
    for (n, len) in [
        (1, 4),
        (724, 4),
        (725, 5),
        (4096, 5),
        (4097, 6),
        (23170, 6),
        (23171, 7),
    ] {
        assert_eq!(suffix_len(n), len, "n = {n}");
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

#[test]
fn canonical_case_and_shapes() {
    assert_eq!(canonical("tck-K3V9"), "TCK-k3v9");
    assert_eq!(canonical("TCK-k3v9"), "TCK-k3v9");
    assert_eq!(canonical("tck-0042"), "TCK-0042");
    assert_eq!(canonical("ab-cd-M2X7"), "AB-CD-m2x7");
    // No Crockford folding: i/l/o/u never occur in an issued id.
    assert_eq!(canonical("TCK-k3vI"), "TCK-k3vi");
    assert!(!is_hash_id("TCK", "TCK-k3vi"));
    assert!(looks_like_id("TCK-k3v9") && looks_like_id("TCK-0042"));
    assert!(looks_like_id("AB-CD-k3v9x"));
    assert!(!looks_like_id("TCK-42") && !looks_like_id("TCK-K3V9") && !looks_like_id("tck-k3v9"));
}

#[test]
fn dir_name_parse_matrix() {
    // Shortcode known.
    for (name, code, want) in [
        ("TCK-k3v9-Slug", "TCK", Some("TCK-k3v9")),
        ("TCK-0042-Slug", "TCK", Some("TCK-0042")),
        ("TCK-12345-Big", "TCK", Some("TCK-12345")),
        ("TCK-k3v9-2fa", "TCK", Some("TCK-k3v9")),
        ("TCK-0042-2024", "TCK", Some("TCK-0042")),
        ("TCK-k3v9-Slug-2", "TCK", Some("TCK-k3v9")),
        ("AB-CD-k3v9-X", "AB-CD", Some("AB-CD-k3v9")),
        ("AB-CD-0001-X", "AB-CD", Some("AB-CD-0001")),
        ("TCK-k3v9", "TCK", None),
        ("TCK-K3V9-Slug", "TCK", None),
        ("TCK-42-Slug", "TCK", None),
        ("KITE-k3v9-Slug", "TCK", None),
        ("_board.md", "TCK", None),
    ] {
        assert_eq!(dir_id(name, code), want, "{name} / {code}");
    }
    // Shortcode-agnostic (the audit's extra scan).
    for (name, want) in [
        ("TCK-k3v9-Slug", Some("TCK-k3v9")),
        ("AB-CD-k3v9-X", Some("AB-CD-k3v9")),
        ("AB-CD-0034-X", Some("AB-CD-0034")),
        ("TCK-k3v9-2fa", Some("TCK-k3v9")),
        ("TCK-0012-3-X", Some("TCK-0012")),
        ("tck-k3v9-x", None),
        ("README.md", None),
        ("TCK-k3v9", None),
    ] {
        assert_eq!(dir_id_any(name), want, "{name}");
    }
}
