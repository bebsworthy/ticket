//! TCK-0137 store-level tests: the stale-write check on update and content
//! writes (nothing written when stale; rank-only writes never stale), the
//! claim / unclaim compare-and-set cores, and the store actor stamping
//! status entries and discussion events.

use tempfile::tempdir;

use ticket::error::ErrorKind;
use ticket::model::{Ticket, TicketStatus};
use ticket::store::{BoardPosition, ContentTarget, NewTicket, Store, TicketPatch};

fn create(store: &Store, title: &str) -> Ticket {
    store
        .create_ticket(
            "TCK",
            NewTicket {
                title: title.to_string(),
                status: TicketStatus::Todo,
                theme: None,
                release: None,
            },
        )
        .unwrap()
}

#[test]
fn expect_revision_guards_update_and_content_writes() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Guarded");
    let stale = ticket.revision.clone();
    let (_, moved) = store
        .update_ticket(
            &ticket.id,
            &TicketPatch {
                title: Some("Moved".into()),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    // Update: stale → Conflict, nothing written.
    let err = store
        .update_ticket(
            &ticket.id,
            &TicketPatch {
                title: Some("Mine".into()),
                expect_revision: Some(stale.clone()),
                ..TicketPatch::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert_eq!(err.details["current_revision"], moved.revision.as_str());
    let now = store.get_ticket(&ticket.id).unwrap().unwrap();
    assert_eq!(now.title, "Moved");
    assert_eq!(now.modified_at, moved.modified_at);
    // Content: stale → Conflict, nothing written; current → written.
    let err = store
        .set_ticket_content_expecting(&ticket.id, ContentTarget::Desc, "Body.\n", Some(&stale))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert_eq!(
        store.get_ticket(&ticket.id).unwrap().unwrap().description,
        ""
    );
    let write = store
        .set_ticket_content_expecting(
            &ticket.id,
            ContentTarget::Desc,
            "Body.\n",
            Some(&moved.revision),
        )
        .unwrap();
    assert_eq!(write.new.description, "Body.\n");
    // A rank-only write (a drag) never moves the revision, so it does not
    // stale a reader.
    let other = create(&store, "Other");
    let before = store.get_ticket(&ticket.id).unwrap().unwrap().revision;
    let (_, dragged) = store
        .update_ticket(
            &ticket.id,
            &TicketPatch {
                position: Some(BoardPosition::After(other.id.clone())),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    assert_eq!(dragged.revision, before);
    store
        .update_ticket(
            &ticket.id,
            &TicketPatch {
                title: Some("After the drag".into()),
                expect_revision: Some(before),
                ..TicketPatch::default()
            },
        )
        .unwrap();
}

#[test]
fn claim_and_unclaim_compare_and_set() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Work");
    let (old, new, _) = store.claim_ticket(&ticket.id, "alice", None).unwrap();
    assert_eq!(old.assignee, None);
    assert_eq!(new.assignee.as_deref(), Some("alice"));
    assert_eq!(new.status, "doing");
    assert_eq!(
        new.status_history.last().unwrap().actor.as_deref(),
        Some("alice")
    );
    assert_ne!(
        new.revision, old.revision,
        "the assignee is revision-covered"
    );
    for actor in ["bob", "alice"] {
        let err = store.claim_ticket(&ticket.id, actor, None).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Conflict, "{actor}");
        assert!(ticket::store::is_lost_claim(&err));
        assert_eq!(err.details["assignee"], "alice");
    }
    let err = store.unclaim_ticket(&ticket.id, "bob").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    let (_, released) = store.unclaim_ticket(&ticket.id, "alice").unwrap();
    assert_eq!(released.assignee, None);
    assert_eq!(released.status, "doing", "status untouched");
    assert!(
        store.unclaim_ticket(&ticket.id, "alice").is_err(),
        "no longer held"
    );
    // Closed: Invalid.
    store
        .update_ticket(
            &ticket.id,
            &TicketPatch {
                status: Some(TicketStatus::Done),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    let err = store.claim_ticket(&ticket.id, "bob", None).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    // A plain `assignee` patch sets and clears without a guard.
    let other = create(&store, "Other");
    let (_, set) = store
        .update_ticket(
            &other.id,
            &TicketPatch {
                assignee: Some(Some("zed".into())),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    assert_eq!(set.assignee.as_deref(), Some("zed"));
    assert_eq!(set.status, "todo");
    let err = store
        .update_ticket(
            &other.id,
            &TicketPatch {
                assignee: Some(Some("bad\nname".into())),
                ..TicketPatch::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
}

#[test]
fn the_store_actor_stamps_moves_creation_and_events() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let anon = create(&store, "Anon");
    assert_eq!(anon.status_history[0].actor, None);
    store.set_actor(Some("ada".into()));
    let made = create(&store, "Made");
    assert_eq!(made.status_history[0].actor.as_deref(), Some("ada"));
    let (_, moved) = store
        .update_ticket(
            &made.id,
            &TicketPatch {
                status: Some(TicketStatus::Doing),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    assert_eq!(moved.status_history[1].actor.as_deref(), Some("ada"));
    // The imported path records no actor.
    let (_, imported, _) = store
        .update_ticket_imported(
            &made.id,
            &TicketPatch {
                status: Some(TicketStatus::Todo),
                ..TicketPatch::default()
            },
            None,
            None,
        )
        .unwrap();
    assert_eq!(imported.status_history.last().unwrap().actor, None);
    // Questions record their asker.
    let views = store
        .add_questions(
            &made.id,
            &[ticket::store::NewQuestion {
                body: ticket::discussion::QuestionBody::plain("Why?".into(), vec![]),
            }],
        )
        .unwrap();
    assert_eq!(views[0].question.asked_by.as_deref(), Some("ada"));
    let events = store.discussion_events(&made.id).unwrap();
    assert_eq!(events[0].by.as_deref(), Some("ada"));
}
