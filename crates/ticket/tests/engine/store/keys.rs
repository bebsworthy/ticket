//! TCK-218a: the idempotency keys of `task new --key` in the store — the
//! lookup and the insert are one transaction, a key lives as long as its
//! ticket's row.

use std::sync::{Arc, Barrier};
use std::thread;

use tempfile::tempdir;

use ticket::error::{ErrorKind, TicketError};
use ticket::model::{Ticket, TicketStatus};
use ticket::store::{DeletedFilter, NewDocuments, NewTicket, Store, TicketFilter};

fn keyed(
    store: &Store,
    title: &str,
    theme: Option<&str>,
    parent: Option<&str>,
    key: &str,
) -> Result<(Ticket, bool), TicketError> {
    let input = NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: theme.map(str::to_string),
        release: None,
    };
    store.create_ticket_keyed(
        "TCK",
        input,
        NewDocuments::default(),
        &|_| Ok(()),
        parent,
        Some(key),
    )
}

fn tickets(store: &Store) -> usize {
    store
        .list_tickets(&TicketFilter {
            deleted: DeletedFilter::Include,
            ..TicketFilter::default()
        })
        .unwrap()
        .len()
}

#[test]
fn a_known_key_returns_its_ticket_untouched() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let (first, created) = keyed(&store, "One", None, None, "run-7").unwrap();
    assert!(created);
    // Another title, a theme and a parent that do not exist: the key decides.
    let (again, created) = keyed(&store, "Two", Some("nope"), Some("TCK-zzzz"), "run-7").unwrap();
    assert!(!created);
    assert_eq!(again, first);
    // Byte for byte: another case is another key.
    let (other, created) = keyed(&store, "Three", None, None, "RUN-7").unwrap();
    assert!(created);
    assert_ne!(other.id, first.id);
    assert_eq!(tickets(&store), 2);
    assert_eq!(
        store.key_of_ticket(&first.id).unwrap().as_deref(),
        Some("run-7")
    );
}

#[test]
fn a_refused_create_records_no_key() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    keyed(&store, "One", Some("nope"), None, "run-7").unwrap_err();
    keyed(&store, "One", None, Some("TCK-zzzz"), "run-7").unwrap_err();
    assert_eq!(store.ticket_for_key("run-7").unwrap(), None);
    assert!(keyed(&store, "One", None, None, "run-7").unwrap().1);
}

#[test]
fn a_soft_deleted_ticket_holds_its_key_and_a_purge_frees_it() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let (first, _) = keyed(&store, "One", None, None, "run-7").unwrap();
    store.soft_delete_ticket(&first.id).unwrap();
    let (again, created) = keyed(&store, "One", None, None, "run-7").unwrap();
    assert!(!created);
    assert_eq!(again.id, first.id);
    assert!(again.deleted_at.is_some());

    store.purge_ticket(&first.id).unwrap();
    assert_eq!(store.ticket_for_key("run-7").unwrap(), None);
    let (second, created) = keyed(&store, "One", None, None, "run-7").unwrap();
    assert!(created);
    assert_ne!(second.id, first.id);
}

#[test]
fn keys_are_validated_before_anything_is_written() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let long = "é".repeat(201);
    for (key, message) in [
        ("", "key cannot be empty"),
        ("  ", "key cannot be empty"),
        (" a", "key cannot start or end with whitespace"),
        ("a\n", "key cannot start or end with whitespace"),
        ("a\nb", "key contains a control character (U+000A)"),
        (long.as_str(), "key is longer than 200 characters"),
    ] {
        let err = keyed(&store, "One", None, None, key).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{key:?}");
        assert_eq!(err.message, message, "{key:?}");
    }
    assert_eq!(tickets(&store), 0);
    let longest = "é".repeat(200);
    for key in ["build 42: step/1 \"x\"", longest.as_str()] {
        assert!(keyed(&store, "One", None, None, key).unwrap().1, "{key}");
    }
}

/// Separate connections, as writers outside the mirror lock would have.
#[test]
fn racing_creates_with_one_key_give_one_ticket() {
    let tmp = tempdir().unwrap();
    Store::open(tmp.path()).unwrap(); // create + migrate before racing
    let barrier = Arc::new(Barrier::new(4));
    let racers: Vec<_> = (0..4)
        .map(|_| {
            let root = tmp.path().to_path_buf();
            let barrier = barrier.clone();
            thread::spawn(move || {
                let store = Store::open(&root).unwrap();
                barrier.wait();
                (0..10)
                    .map(|i| {
                        let key = format!("race-{i}");
                        let (ticket, created) = keyed(&store, "Race", None, None, &key).unwrap();
                        (ticket.id, created)
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let runs: Vec<_> = racers.into_iter().map(|r| r.join().unwrap()).collect();
    for i in 0..10 {
        assert!(runs.iter().all(|run| run[i].0 == runs[0][i].0), "{runs:?}");
        let creations = runs.iter().filter(|run| run[i].1).count();
        assert_eq!(creations, 1, "key {i}: {runs:?}");
    }
    assert_eq!(tickets(&Store::open(tmp.path()).unwrap()), 10);
}
