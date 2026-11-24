//! TCK-6whs store-level tests: a claim's lease is set by the claim, renewed
//! by its holder, ends with the claim, and once expired is taken over by
//! exactly one reclaimer. The clock is moved (`advance_for_tests`), never
//! waited for.

use std::path::Path;

use rusqlite::Connection;
use serde_json::json;
use tempfile::{tempdir, TempDir};

use ticket::clock::{advance_for_tests, now_utc};
use ticket::error::{ErrorKind, TicketError};
use ticket::model::{Ticket, TicketStatus};
use ticket::store::{
    is_lost_claim, ClaimMode, ClaimRequest, ExpiredLease, NewTicket, Store, TicketFilter,
    TicketPatch,
};

const HOUR: i64 = 60 * 60;

fn store() -> (TempDir, Store) {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    (tmp, store)
}

fn create(store: &Store, title: &str) -> String {
    let new = NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: None,
        release: None,
    };
    store.create_ticket("TCK", new).unwrap().id
}

fn take(
    store: &Store,
    id: &str,
    actor: &str,
    mode: ClaimMode,
    ttl: Option<i64>,
) -> Result<Ticket, TicketError> {
    let request = ClaimRequest {
        ttl,
        ..ClaimRequest::new(actor, mode)
    };
    store.claim(id, &request).map(|(_, new, _)| new)
}

fn leased(store: &Store, id: &str, actor: &str, ttl: i64) -> Ticket {
    take(store, id, actor, ClaimMode::Unassigned, Some(ttl)).unwrap()
}

fn get(store: &Store, id: &str) -> Ticket {
    store.get_ticket(id).unwrap().unwrap()
}

fn patch(store: &Store, id: &str, patch: TicketPatch) -> Ticket {
    store.update_ticket(id, &patch).unwrap().1
}

/// Why an open ticket is not ready; the `ready` filter agrees (TCK-p3gf).
fn why(store: &Store, id: &str) -> String {
    let filter = TicketFilter {
        ready: true,
        ..TicketFilter::default()
    };
    let listed = store.list_tickets(&filter).unwrap();
    let reasons = store.not_ready().unwrap();
    assert_eq!(
        listed.iter().any(|ticket| ticket.id == id),
        !reasons.contains_key(id)
    );
    reasons.get(id).map(ToString::to_string).unwrap_or_default()
}

#[test]
fn a_claim_is_held_since_now_and_leased_only_when_asked() {
    let (_tmp, store) = store();
    let (plain, with) = (create(&store, "Plain"), create(&store, "Leased"));
    assert_eq!(get(&store, &plain).claimed_at, None);
    advance_for_tests(HOUR);
    let plain = take(&store, &plain, "alice", ClaimMode::Unassigned, None).unwrap();
    assert!(plain.claimed_at.unwrap() > plain.created_at);
    assert_eq!(plain.lease, None, "a claim never expires on its own");
    let before = now_utc();
    let with = leased(&store, &with, "alice", 2 * HOUR);
    let lease = with.lease.unwrap();
    assert_eq!(lease.ttl, 2 * HOUR);
    assert!(lease.expires_at > before && !lease.expired());
    advance_for_tests(2 * HOUR + 1);
    assert!(lease.expired());
}

/// The lease and the claim stamp are no part of what the mirror holds.
#[test]
fn a_heartbeat_moves_the_lease_and_nothing_else() {
    let (_tmp, store) = store();
    let id = create(&store, "Work");
    let claimed = leased(&store, &id, "alice", HOUR);
    advance_for_tests(HOUR / 2);
    let beat = store.heartbeat(&id, "alice", None).unwrap();
    let (old, new) = (claimed.lease.clone().unwrap(), beat.lease.clone().unwrap());
    assert_eq!(new.ttl, HOUR);
    assert!(new.expires_at > old.expires_at);
    let mut same = beat.clone();
    same.lease = claimed.lease.clone();
    assert_eq!(same, claimed, "no modified_at, no revision, no claim stamp");
    // A length of its own replaces the lease's.
    let beat = store.heartbeat(&id, "alice", Some(3 * HOUR)).unwrap();
    assert_eq!(beat.lease.as_ref().unwrap().ttl, 3 * HOUR);
    // A late one renews an expired lease nobody took.
    advance_for_tests(4 * HOUR);
    assert!(get(&store, &id).lease.unwrap().expired());
    assert!(!store
        .heartbeat(&id, "alice", None)
        .unwrap()
        .lease
        .unwrap()
        .expired());
}

#[test]
fn only_the_holder_of_a_lease_heartbeats() {
    let (_tmp, store) = store();
    let id = create(&store, "Work");
    let err = store.heartbeat(&id, "alice", None).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict, "unassigned");
    leased(&store, &id, "alice", HOUR);
    let err = store.heartbeat(&id, "bob", Some(HOUR)).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(is_lost_claim(&err));
    assert_eq!(err.details["assignee"], "alice");
    // A claim without a lease gets one only when its length is given.
    let plain = create(&store, "Plain");
    store.claim_ticket(&plain, "alice", None).unwrap();
    let err = store.heartbeat(&plain, "alice", None).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(store
        .heartbeat(&plain, "alice", Some(HOUR))
        .unwrap()
        .lease
        .is_some());
    // Held, but not started: a lease belongs to a ticket in doing.
    let held = create(&store, "Held");
    let assigned = TicketPatch {
        assignee: Some(Some("alice".into())),
        ..TicketPatch::default()
    };
    patch(&store, &held, assigned);
    let err = store.heartbeat(&held, "alice", Some(HOUR)).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    // A ticket in the trash.
    store.soft_delete_ticket(&id).unwrap();
    let err = store.heartbeat(&id, "alice", None).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
}

/// A lease ends with the claim: unclaim, another assignee, or the ticket
/// leaving doing. The claim stamp follows the holder.
#[test]
fn a_lease_ends_when_the_holder_or_the_status_changes() {
    let (_tmp, store) = store();
    let edits: [(&str, TicketPatch); 4] = [
        (
            "another holder",
            TicketPatch {
                assignee: Some(Some("bob".into())),
                ..TicketPatch::default()
            },
        ),
        (
            "nobody",
            TicketPatch {
                assignee: Some(None),
                ..TicketPatch::default()
            },
        ),
        (
            "done",
            TicketPatch {
                status: Some(TicketStatus::Done),
                ..TicketPatch::default()
            },
        ),
        (
            "back to todo",
            TicketPatch {
                status: Some(TicketStatus::Todo),
                ..TicketPatch::default()
            },
        ),
    ];
    for (what, edit) in edits {
        let id = create(&store, what);
        let claimed = leased(&store, &id, "alice", HOUR);
        advance_for_tests(60);
        let now = patch(&store, &id, edit);
        assert_eq!(now.lease, None, "{what}");
        assert_eq!(get(&store, &id).lease, None, "{what}");
        match now.assignee.as_deref() {
            None => assert_eq!(now.claimed_at, None, "{what}"),
            Some("alice") => assert_eq!(now.claimed_at, claimed.claimed_at, "{what}"),
            Some(_) => assert!(now.claimed_at > claimed.claimed_at, "{what}"),
        }
    }
    let id = create(&store, "unclaim");
    leased(&store, &id, "alice", HOUR);
    let (_, released) = store.unclaim_ticket(&id, "alice").unwrap();
    assert_eq!((released.lease, released.claimed_at), (None, None));
    // Any other edit leaves both alone.
    let id = create(&store, "title");
    let claimed = leased(&store, &id, "alice", HOUR);
    let retitle = TicketPatch {
        title: Some("Renamed".into()),
        ..TicketPatch::default()
    };
    let now = patch(&store, &id, retitle);
    assert_eq!(
        (&now.lease, &now.claimed_at),
        (&claimed.lease, &claimed.claimed_at)
    );
}

#[test]
fn reclaim_takes_an_expired_lease_and_nothing_else() {
    let (_tmp, store) = store();
    let reclaim = |id: &str, actor: &str, ttl| take(&store, id, actor, ClaimMode::Expired, ttl);
    let refused = |id: &str, says: &str| {
        let err = reclaim(id, "bob", None).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Conflict, "{says}");
        assert!(is_lost_claim(&err), "{err:?}");
        assert!(err.message.contains(says), "{}", err.message);
        err
    };
    let id = create(&store, "Work");
    let err = refused(&id, "is not claimed");
    assert_eq!(err.details["assignee"], json!(null));
    let plain = create(&store, "Plain");
    store.claim_ticket(&plain, "alice", None).unwrap();
    refused(&plain, "is claimed by alice without a lease");
    let claimed = leased(&store, &id, "alice", HOUR);
    let err = refused(&id, "is claimed by alice, whose lease runs until");
    assert_eq!(
        err.details["lease"],
        json!(claimed.lease.as_ref().unwrap()),
        "the loser reads the lease from the error"
    );
    assert_eq!(
        get(&store, &id),
        claimed,
        "a refused reclaim writes nothing"
    );

    advance_for_tests(HOUR);
    // `claim` stays strict, and says how to take it.
    let err = take(&store, &id, "bob", ClaimMode::Unassigned, None).unwrap_err();
    assert!(is_lost_claim(&err));
    assert!(err.message.contains("reclaim"), "{}", err.message);
    let taken = reclaim(&id, "bob", None).unwrap();
    assert_eq!(taken.assignee.as_deref(), Some("bob"));
    assert_eq!(taken.status, "doing");
    assert!(taken.claimed_at > claimed.claimed_at);
    assert_eq!(taken.lease, None, "a human's claim has no lease unasked");
    assert_eq!(
        taken.status_history.len(),
        claimed.status_history.len(),
        "the ticket never left doing"
    );
    // The last holder finds out on its next heartbeat.
    let err = store.heartbeat(&id, "alice", None).unwrap_err();
    assert_eq!(err.details["assignee"], "bob");
}

#[test]
fn an_agent_that_reclaims_keeps_the_lease_length() {
    let (_tmp, store) = store();
    let id = create(&store, "Work");
    leased(&store, &id, "agent:a for ada", HOUR);
    advance_for_tests(HOUR);
    let taken = take(&store, &id, "agent:b for ada", ClaimMode::Expired, None).unwrap();
    assert_eq!(taken.lease.unwrap().ttl, HOUR);
    advance_for_tests(HOUR);
    let taken = take(&store, &id, "agent:c for ada", ClaimMode::Expired, Some(60)).unwrap();
    assert_eq!(taken.lease.unwrap().ttl, 60);
}

/// The winner's claim is a new one, so a second reclaim finds none expired,
/// even by the same actor (two agents that share an identity).
#[test]
fn one_reclaimer_wins() {
    for actors in [["bob", "cat"], ["agent:x for ada", "agent:x for ada"]] {
        let (tmp, store) = store();
        let id = create(&store, "Contested");
        leased(&store, &id, "alice", HOUR);
        expire(tmp.path(), &id);
        let won = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8)
                .map(|n| {
                    let (root, id, actor) = (tmp.path(), &id, actors[n % 2]);
                    scope.spawn(move || {
                        let store = Store::open(root).unwrap();
                        take(&store, id, actor, ClaimMode::Expired, None)
                            .map_err(|err| assert!(is_lost_claim(&err), "{err:?}"))
                            .is_ok()
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .filter(|won| *won)
                .count()
        });
        assert_eq!(won, 1, "{actors:?}");
    }
}

/// Threads run on the wall clock: the lease is aged instead.
fn expire(root: &Path, id: &str) {
    let conn = Connection::open(root.join(".ticket/ticket.db")).unwrap();
    conn.execute(
        "UPDATE tickets SET lease_expires_at = '2020-01-01T00:00:00Z' WHERE id = ?1",
        [id],
    )
    .unwrap();
}

/// The one readiness rule: a running lease is a holder, an expired one is
/// nobody.
#[test]
fn an_expired_lease_is_nobody_to_readiness() {
    let (_tmp, store) = store();
    let id = create(&store, "Work");
    let claimed = leased(&store, &id, "alice", HOUR);
    let until = claimed.lease.unwrap().expires_at;
    assert_eq!(
        why(&store, &id),
        format!("assigned to alice (lease until {until})")
    );
    assert_eq!(
        store.not_ready().unwrap()[&id].json(),
        json!([{ "kind": "assigned", "assignee": "alice", "expires_at": until }])
    );
    let err = store.claim_ready_ticket(&id, "bob").unwrap_err();
    assert_eq!(err.details["assignee"], "alice");
    assert_eq!(store.expired_leases().unwrap(), []);

    advance_for_tests(HOUR);
    assert_eq!(why(&store, &id), "");
    assert_eq!(
        store.expired_leases().unwrap(),
        [ExpiredLease {
            id: id.clone(),
            assignee: "alice".into(),
            expires_at: until
        }]
    );
    let (_, taken, _) = store.claim_ready_ticket(&id, "bob").unwrap();
    assert_eq!(taken.assignee.as_deref(), Some("bob"));
    assert_eq!(store.expired_leases().unwrap(), []);
    // Its blockers count as before: taken back by nobody while blocked.
    store.unclaim_ticket(&id, "bob").unwrap();
    leased(&store, &id, "alice", HOUR);
    let blocker = create(&store, "Blocker");
    store
        .link_add(&id, ticket::store::LinkKind::BlockedBy, &blocker)
        .unwrap();
    advance_for_tests(HOUR);
    assert_eq!(why(&store, &id), format!("blocked by {blocker}"));
    assert!(store.claim_ready_ticket(&id, "bob").is_err());
}
