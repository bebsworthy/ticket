//! TCK-sc5p: the one readiness rule ([`Store::not_ready`]) — its truth
//! table, and the claim that judges it inside its own transaction.

use serde_json::json;
use tempfile::{tempdir, TempDir};

use ticket::discussion::QuestionBody;
use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::store::{
    is_lost_claim, DeletedFilter, LinkKind, NewQuestion, NewTicket, Store, TicketFilter,
    TicketPatch,
};

fn store() -> (TempDir, Store) {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    (tmp, store)
}

fn create(store: &Store, title: &str) -> String {
    let input = NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: None,
        release: None,
    };
    store.create_ticket("TCK", input).unwrap().id
}

fn mv(store: &Store, id: &str, status: TicketStatus) {
    let patch = TicketPatch {
        status: Some(status),
        ..TicketPatch::default()
    };
    store.update_ticket(id, &patch).unwrap();
}

fn ask(store: &Store, id: &str, blocking: bool) -> String {
    let body = QuestionBody {
        blocking,
        ..QuestionBody::plain("Which one?".into(), vec!["A".into(), "B".into()])
    };
    let added = store.add_questions(id, &[NewQuestion { body }]).unwrap();
    added[0].question.id.clone()
}

fn blocked_by(store: &Store, id: &str, blocker: &str) {
    store.link_add(id, LinkKind::BlockedBy, blocker).unwrap();
}

fn parent(store: &Store, child: &str, of: &str) {
    store.link_add(child, LinkKind::Parent, of).unwrap();
}

/// The reasons as the shared wording; `""` is ready. The list's `ready`
/// filter must say the same of every ticket (TCK-p3gf).
fn why(store: &Store, id: &str) -> String {
    let mut reasons = store.not_ready().unwrap();
    let open = store
        .list_tickets(&TicketFilter {
            open_only: true,
            ..TicketFilter::default()
        })
        .unwrap();
    let want: Vec<String> = open
        .into_iter()
        .map(|ticket| ticket.id)
        .filter(|id| !reasons.contains_key(id))
        .collect();
    assert_eq!(ready(store, DeletedFilter::Exclude), want);
    reasons
        .remove(id)
        .map(|reasons| reasons.to_string())
        .unwrap_or_default()
}

/// The ids the `ready` filter lists, checked against its count.
fn ready(store: &Store, deleted: DeletedFilter) -> Vec<String> {
    let filter = TicketFilter {
        ready: true,
        deleted,
        ..TicketFilter::default()
    };
    let rows = store.list_tickets_with_counts(&filter).unwrap();
    assert_eq!(store.count_tickets(&filter).unwrap(), rows.len());
    let ids: Vec<String> = rows.into_iter().map(|row| row.ticket.id).collect();
    let plain = store.list_tickets(&filter).unwrap();
    assert_eq!(ids, plain.into_iter().map(|t| t.id).collect::<Vec<_>>());
    ids
}

/// TCK-p3gf: the filter keeps what can start now, whatever the other
/// filters say, and its total ignores the window.
#[test]
fn the_ready_filter_composes_and_counts_past_the_window() {
    let (_tmp, store) = store();
    let ids: Vec<String> = (0..5).map(|n| create(&store, &format!("T{n}"))).collect();
    blocked_by(&store, &ids[1], &ids[0]);
    ask(&store, &ids[2], true);
    mv(&store, &ids[3], TicketStatus::Done);
    store.soft_delete_ticket(&ids[4]).unwrap();
    let free = create(&store, "Free");
    let claimed = create(&store, "Claimed");
    store
        .claim_ticket(&claimed, "agent:a for Ada", None)
        .unwrap();
    let mut want = vec![ids[0].clone(), free.clone()];
    want.sort();
    for deleted in [DeletedFilter::Exclude, DeletedFilter::Include] {
        let mut got = ready(&store, deleted);
        got.sort();
        assert_eq!(got, want, "{deleted:?}");
    }
    assert!(ready(&store, DeletedFilter::Only).is_empty());
    let filter = |f: fn(&mut TicketFilter)| {
        let mut filter = TicketFilter {
            ready: true,
            ..TicketFilter::default()
        };
        f(&mut filter);
        let rows = store.list_tickets_with_counts(&filter).unwrap();
        (rows.len(), store.count_tickets(&filter).unwrap())
    };
    assert_eq!(filter(|f| f.limit = Some(1)), (1, 2));
    assert_eq!(filter(|f| f.closed_only = true), (0, 0));
    assert_eq!(filter(|f| f.statuses = vec!["todo".into()]), (2, 2));
    assert_eq!(filter(|f| f.statuses = vec!["doing".into()]), (0, 0));
}

#[test]
fn every_open_blocker_must_close() {
    let (_tmp, store) = store();
    let t = create(&store, "T");
    assert_eq!(why(&store, &t), "");
    let mut blockers = [
        create(&store, "X"),
        create(&store, "Y"),
        create(&store, "Z"),
    ];
    blockers.sort();
    for blocker in &blockers {
        blocked_by(&store, &t, blocker);
    }
    let [a, b, c] = &blockers;
    assert_eq!(why(&store, &t), format!("blocked by {a}, {b}, {c}"));
    // Done, canceled and deleted blockers no longer block; one open one
    // still does.
    mv(&store, a, TicketStatus::Done);
    mv(&store, b, TicketStatus::Canceled);
    assert_eq!(why(&store, &t), format!("blocked by {c}"));
    store.soft_delete_ticket(c).unwrap();
    assert_eq!(why(&store, &t), "");
    // Every open status blocks.
    for status in [
        TicketStatus::Idea,
        TicketStatus::Backlog,
        TicketStatus::Todo,
        TicketStatus::Doing,
    ] {
        mv(&store, a, status);
        assert_eq!(why(&store, &t), format!("blocked by {a}"), "{status:?}");
    }
}

#[test]
fn only_direct_blocks_edges_gate() {
    let (_tmp, store) = store();
    let (t, done, root) = (
        create(&store, "T"),
        create(&store, "Done blocker"),
        create(&store, "Its blocker"),
    );
    blocked_by(&store, &t, &done);
    blocked_by(&store, &done, &root);
    mv(&store, &done, TicketStatus::Done);
    assert_eq!(
        why(&store, &t),
        "",
        "a closed blocker's blocker is not ours"
    );
    let friend = create(&store, "Friend");
    store.link_add(&t, LinkKind::Related, &friend).unwrap();
    assert_eq!(why(&store, &t), "", "related never gates");
    // A closed or deleted ticket has no reasons to list.
    blocked_by(&store, &done, &friend);
    assert!(!store.not_ready().unwrap().contains_key(&done));
}

#[test]
fn children_inherit_their_ancestors_blockers() {
    let (_tmp, store) = store();
    let (grand, mid, child) = (
        create(&store, "Grandparent"),
        create(&store, "Parent"),
        create(&store, "Child"),
    );
    parent(&store, &mid, &grand);
    parent(&store, &child, &mid);
    let outside = create(&store, "Outside");
    blocked_by(&store, &grand, &outside);
    let inherited = format!("blocked by {outside} (via {grand})");
    assert_eq!(why(&store, &mid), inherited);
    assert_eq!(why(&store, &child), inherited);
    assert_eq!(why(&store, &grand), format!("blocked by {outside}"));
    // Direct and inherited: named once, as the direct one.
    blocked_by(&store, &child, &outside);
    assert_eq!(why(&store, &child), format!("blocked by {outside}"));
    store
        .link_remove(&child, LinkKind::BlockedBy, &outside)
        .unwrap();
    // A closed ancestor passes nothing on; a closed one in between does
    // not cut the line.
    mv(&store, &mid, TicketStatus::Done);
    assert_eq!(why(&store, &child), inherited);
    mv(&store, &grand, TicketStatus::Canceled);
    assert_eq!(why(&store, &child), "");
    mv(&store, &grand, TicketStatus::Backlog);
    mv(&store, &outside, TicketStatus::Done);
    assert_eq!(why(&store, &child), "");
}

/// "The parent is blocked by its children" is a common way to say "finish
/// the parent last": it must not stop the children.
#[test]
fn a_blocker_inside_the_ancestors_family_is_not_inherited() {
    let (_tmp, store) = store();
    let (feature, first, second, grandchild) = (
        create(&store, "Feature"),
        create(&store, "First"),
        create(&store, "Second"),
        create(&store, "Grandchild"),
    );
    parent(&store, &first, &feature);
    parent(&store, &second, &feature);
    parent(&store, &grandchild, &first);
    blocked_by(&store, &feature, &first);
    blocked_by(&store, &feature, &grandchild);
    assert_ne!(why(&store, &feature), "");
    assert_eq!(why(&store, &first), "");
    assert_eq!(why(&store, &second), "");
    assert_eq!(why(&store, &grandchild), "");
    // A sibling's own edge still gates, and its child inherits that one.
    blocked_by(&store, &first, &second);
    assert_eq!(why(&store, &first), format!("blocked by {second}"));
    assert_eq!(
        why(&store, &grandchild),
        format!("blocked by {second} (via {first})")
    );
}

#[test]
fn a_parent_with_open_children_is_ready() {
    let (_tmp, store) = store();
    let (feature, child) = (create(&store, "Feature"), create(&store, "Child"));
    parent(&store, &child, &feature);
    assert_eq!(why(&store, &feature), "");
}

/// q-m2as7pr: only open blocking questions, and only the ticket's own.
#[test]
fn only_open_blocking_questions_gate() {
    let (_tmp, store) = store();
    let (t, child) = (create(&store, "T"), create(&store, "Child"));
    parent(&store, &child, &t);
    ask(&store, &t, false);
    assert_eq!(why(&store, &t), "", "a plain question never gates");
    let qid = ask(&store, &t, true);
    assert_eq!(
        why(&store, &t),
        format!("waiting on blocking question {qid}")
    );
    assert_eq!(why(&store, &child), "", "questions are not inherited");
    // A clarify request leaves it open.
    store.clarify_question(&t, &qid, None).unwrap();
    assert_ne!(why(&store, &t), "");
    // Decided is enough: the agent acts on the answer, then resolves.
    store.approve_suggestion(&t, &qid, 1).unwrap();
    assert_eq!(why(&store, &t), "");
    store.unapprove_suggestion(&t, &qid, None).unwrap();
    assert_ne!(why(&store, &t), "");
    store.approve_suggestion(&t, &qid, 1).unwrap();
    store.resolve_question(&t, &qid).unwrap();
    assert_eq!(why(&store, &t), "");
    // Reopening asks again.
    store.reopen_question(&t, &qid).unwrap();
    assert_ne!(why(&store, &t), "");
}

#[test]
fn an_assignee_gates_and_reasons_combine_in_one_order() {
    let (_tmp, store) = store();
    let (t, blocker) = (create(&store, "T"), create(&store, "Blocker"));
    let patch = TicketPatch {
        assignee: Some(Some("ada".into())),
        ..TicketPatch::default()
    };
    store.update_ticket(&t, &patch).unwrap();
    assert_eq!(why(&store, &t), "assigned to ada");
    let qid = ask(&store, &t, true);
    blocked_by(&store, &t, &blocker);
    assert_eq!(
        why(&store, &t),
        format!("blocked by {blocker}; waiting on blocking question {qid}; assigned to ada")
    );
    assert_eq!(
        store.not_ready().unwrap()[&t].json(),
        json!([
            { "kind": "blocked", "blocker": blocker, "via": null },
            { "kind": "question", "question": qid },
            { "kind": "assigned", "assignee": "ada" },
        ])
    );
}

/// `next --claim` picks from a scan; a blocker or a blocking question that
/// lands before the claim loses it, and nothing is written.
#[test]
fn claim_ready_judges_readiness_in_the_claims_transaction() {
    let (_tmp, store) = store();
    let (t, blocker) = (create(&store, "T"), create(&store, "Blocker"));
    blocked_by(&store, &t, &blocker);
    let err = store.claim_ready_ticket(&t, "ada").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(is_lost_claim(&err), "{err:?}");
    assert_eq!(err.details["reasons"][0]["blocker"], blocker.as_str());
    store
        .link_remove(&t, LinkKind::BlockedBy, &blocker)
        .unwrap();
    let qid = ask(&store, &t, true);
    let err = store.claim_ready_ticket(&t, "ada").unwrap_err();
    assert!(is_lost_claim(&err), "{err:?}");
    assert_eq!(err.details["reasons"][0]["question"], qid.as_str());
    let now = store.get_ticket(&t).unwrap().unwrap();
    assert_eq!((now.assignee, now.status.as_str()), (None, "todo"));
    store.approve_suggestion(&t, &qid, 1).unwrap();
    let (_, new, _) = store.claim_ready_ticket(&t, "ada").unwrap();
    assert_eq!(new.assignee.as_deref(), Some("ada"));
    // Held: the guarded UPDATE's verdict, naming the holder.
    let err = store.claim_ready_ticket(&t, "bob").unwrap_err();
    assert_eq!(err.details["assignee"], "ada");
    // Naming a ticket is deliberate: a plain claim does not judge it.
    let other = create(&store, "Blocked");
    blocked_by(&store, &other, &blocker);
    store.claim_ticket(&other, "bob", None).unwrap();
}
