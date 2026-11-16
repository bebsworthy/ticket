//! TCK-0015 storage-layer tests: id allocation in ONE transaction with the
//! inserts (rollback frees the range — no id consumed on failure), the
//! lifecycle transitions and their guards, and the ticket-row invariance
//! (modified_at bumps; hashes/revision never move). The command-layer
//! outputs and mirror behavior live in `questions_commands.rs`.

use ticket::error::{ErrorKind, TicketError};
use ticket::model::TicketStatus;
use ticket::project::resolution::ResolvedProject;
use ticket::store::{NewQuestion, QuestionFilter};
use ticket::task::new_with;

use crate::common;
use common::Sandbox;

use common::ids;

thread_local! {
    /// TCK-0128: this test's placeholder ↔ real id map (`TCK-0001` = the
    /// first ticket created, …).
    static IDS: ids::Ids = ids::Ids::new();
}

/// `text` with every placeholder id replaced by the real one.
fn r(text: &str) -> String {
    IDS.with(|ids| ids.real(text))
}

/// Create a ticket through the `task new` core and learn its id.
fn create(resolved: &mut ResolvedProject, title: &str) {
    let out = new_with(resolved, title, TicketStatus::Todo, None, None).unwrap();
    IDS.with(|ids| ids.learn(out.data["id"].as_str().unwrap()));
}

// --- sandbox ------------------------------------------------------------------

/// Fresh resolved project with one live ticket `TCK-0001`.
fn with_ticket() -> (Sandbox, ResolvedProject) {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    create(&mut resolved, "Questions");
    (sb, resolved)
}

/// `add_questions` that learns the new (random, TCK-0131) ids as
/// `q-00000N` placeholders.
trait AddLearn {
    fn add_q(
        &self,
        ticket: &str,
        batch: &[NewQuestion],
    ) -> Result<Vec<ticket::store::QuestionView>, TicketError>;
}

impl AddLearn for ticket::store::Store {
    fn add_q(
        &self,
        ticket: &str,
        batch: &[NewQuestion],
    ) -> Result<Vec<ticket::store::QuestionView>, TicketError> {
        let out = self.add_questions(ticket, batch);
        if let Ok(views) = &out {
            IDS.with(|ids| {
                for view in views {
                    ids.learn(&view.question.id);
                }
            });
        }
        out
    }
}

fn batch(lines: &[(&str, &[&str])]) -> Vec<NewQuestion> {
    lines
        .iter()
        .map(|(question, suggestions)| NewQuestion {
            body: ticket::discussion::QuestionBody::plain(
                question.to_string(),
                suggestions.iter().map(|text| text.to_string()).collect(),
            ),
        })
        .collect()
}

fn counter(resolved: &ResolvedProject, name: &str) -> i64 {
    resolved
        .store
        .list_counters()
        .unwrap()
        .into_iter()
        .find(|row| row.name == name)
        .map(|row| row.value)
        .unwrap_or(-1)
}

// --- batch add -----------------------------------------------------------------

#[test]
fn batch_add_allocates_q_ids_with_suggestions_in_one_transaction() {
    let (_sb, resolved) = with_ticket();
    let inserted = resolved
        .store
        .add_q(
            &r("TCK-0001"),
            &batch(&[
                ("You want A or B?", &["A", "B"]),
                ("What is the target release?", &[]),
                ("Third?", &["only one"]),
            ]),
        )
        .unwrap();
    let ids: Vec<&str> = inserted.iter().map(|v| v.question.id.as_str()).collect();
    // TCK-0131: random `q-` ids (≥ 7 Crockford chars, never all digits),
    // distinct, batch order kept; the legacy counter is no longer used.
    for id in &ids {
        assert!(ticket::discussion::is_hash_id(id), "{id}");
    }
    assert_eq!(ids, vec![r("q-000001"), r("q-000002"), r("q-000003")]);
    assert_eq!(counter(&resolved, "question"), 0);
    for view in &inserted {
        assert_eq!(view.question.status, "open");
        assert_eq!(view.question.answer_date, None);
        assert!(view.suggestions.iter().all(|s| !s.approved));
    }
    assert_eq!(
        inserted[0]
            .suggestions
            .iter()
            .map(|s| s.idx)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(
        inserted[0]
            .suggestions
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>(),
        vec!["A", "B"]
    );
    assert!(inserted[1].suggestions.is_empty());
    // Listing with no filter sees everything; the open filter is the counts
    // seam `task show` reads.
    let all = resolved
        .store
        .list_questions(&r("TCK-0001"), &QuestionFilter::default())
        .unwrap();
    assert_eq!(all.len(), 3);
    let counts = resolved.store.ticket_counts(&r("TCK-0001")).unwrap();
    assert_eq!(counts.open_questions, 3);
    assert_eq!(
        counts.open_question_ids,
        vec![r("q-000001"), r("q-000002"), r("q-000003")]
    );
}

#[test]
fn failed_batch_rolls_back_rows_events_and_modified_at() {
    let (_sb, resolved) = with_ticket();
    let before = resolved.store.get_ticket(&r("TCK-0001")).unwrap().unwrap();
    // A failure INSIDE the transaction (the second row's insert aborts —
    // a connection-scoped trigger): everything rolls back.
    resolved
        .store
        .conn()
        .execute_batch(
            "CREATE TEMP TRIGGER fail_second AFTER INSERT ON questions \
             WHEN NEW.question = 'second' BEGIN SELECT RAISE(ABORT, 'boom'); END;",
        )
        .unwrap();
    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("first", &[]), ("second", &[])]))
        .unwrap_err();
    let count = |sql: &str| -> i64 {
        resolved
            .store
            .conn()
            .query_row(sql, (), |row| row.get(0))
            .unwrap()
    };
    assert_eq!(
        count("SELECT COUNT(*) FROM questions"),
        0,
        "no row survived"
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM discussion_events"),
        0,
        "no event survived"
    );
    let after = resolved.store.get_ticket(&r("TCK-0001")).unwrap().unwrap();
    assert_eq!(
        after.modified_at, before.modified_at,
        "a failed batch never bumps modified_at"
    );
    assert_eq!(after.revision, before.revision);
    // The next add succeeds.
    resolved
        .store
        .conn()
        .execute_batch("DROP TRIGGER fail_second;")
        .unwrap();
    let inserted = resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("again", &[])]))
        .unwrap();
    assert_eq!(inserted[0].question.id, r("q-000001"));
}

// --- lifecycle -----------------------------------------------------------------

#[test]
fn approve_answer_resolve_walk_the_lifecycle() {
    let (_sb, resolved) = with_ticket();
    resolved
        .store
        .add_q(
            &r("TCK-0001"),
            &batch(&[("You want A or B?", &["Every write", "Debounced"])]),
        )
        .unwrap();

    // Approve suggestion 2 (1-based CLI index): approved flag + answered.
    let view = resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 2)
        .unwrap();
    assert_eq!(view.question.status, "answered");
    assert_eq!(
        view.suggestions
            .iter()
            .map(|s| s.approved)
            .collect::<Vec<_>>(),
        vec![false, true]
    );

    // TCK-6cbv: single choice — approving ANOTHER suggestion switches.
    let view = resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 1)
        .unwrap();
    assert_eq!(
        view.suggestions
            .iter()
            .map(|s| s.approved)
            .collect::<Vec<_>>(),
        vec![true, false]
    );

    // Answer overwrites the single slot and refreshes its date.
    let answered = resolved
        .store
        .answer_question(
            &r("TCK-0001"),
            &r("q-000001"),
            "Every write. Consistency wins.",
        )
        .unwrap();
    assert_eq!(answered.question.status, "answered");
    assert_eq!(
        answered.question.answer_text.as_deref(),
        Some("Every write. Consistency wins.")
    );
    let first_date = answered.question.answer_date.clone().unwrap();
    let rewritten = resolved
        .store
        .answer_question(&r("TCK-0001"), &r("q-000001"), "Debounced after all.")
        .unwrap();
    assert_eq!(
        rewritten.question.answer_text.as_deref(),
        Some("Debounced after all.")
    );
    assert!(rewritten.question.answer_date.unwrap() > first_date);

    // Answered → resolved.
    let resolved_view = resolved
        .store
        .resolve_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    assert_eq!(resolved_view.question.status, "resolved");
    // The answer survives resolution (rendered nowhere in the collapsed id
    // list, but the row keeps it).
    assert_eq!(
        resolved_view.question.answer_text.as_deref(),
        Some("Debounced after all.")
    );

    // Status filters reflect the lifecycle.
    for (status, expected) in [("open", 0usize), ("answered", 0), ("resolved", 1)] {
        let rows = resolved
            .store
            .list_questions(
                &r("TCK-0001"),
                &QuestionFilter {
                    status: Some(status),
                },
            )
            .unwrap();
        assert_eq!(rows.len(), expected, "status {status}");
    }
}

// --- guards --------------------------------------------------------------------

#[test]
fn resolve_on_open_explains_answer_or_approve_first() {
    let (_sb, resolved) = with_ticket();
    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("open one", &["a"])]))
        .unwrap();
    let err = resolved
        .store
        .resolve_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("is open — answer or approve first"),
        "{}",
        err.message
    );
}

#[test]
fn resolve_twice_is_the_idempotent_error() {
    let (_sb, resolved) = with_ticket();
    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("q", &[])]))
        .unwrap();
    resolved
        .store
        .answer_question(&r("TCK-0001"), &r("q-000001"), "do it")
        .unwrap();
    resolved
        .store
        .resolve_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    let err = resolved
        .store
        .resolve_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("already resolved"), "{}", err.message);
}

#[test]
fn approve_index_guard_names_the_valid_range() {
    let (_sb, resolved) = with_ticket();
    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("pick one", &["a", "b"])]))
        .unwrap();
    for bad in [0usize, 3, 99] {
        let err = resolved
            .store
            .approve_suggestion(&r("TCK-0001"), &r("q-000001"), bad)
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(
            err.message
                .contains(&format!("--suggestion {bad}: out of range"))
                && err.message.contains("valid: 1..=2"),
            "{}: {}",
            bad,
            err.message
        );
    }
    // A suggestion-less question has no valid index at all.
    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("no options", &[])]))
        .unwrap();
    let err = resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000002"), 1)
        .unwrap_err();
    assert!(
        err.message.contains("has no suggestions") && err.message.contains("answer"),
        "{}",
        err.message
    );
    // Re-approving the same suggestion is the idempotent error.
    resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 1)
        .unwrap();
    let err = resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 1)
        .unwrap_err();
    assert!(err.message.contains("already approved"), "{}", err.message);
}

#[test]
fn resolved_questions_are_terminal_for_answer_and_approve() {
    let (_sb, resolved) = with_ticket();
    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("done?", &["x"])]))
        .unwrap();
    resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 1)
        .unwrap();
    resolved
        .store
        .resolve_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    let err = resolved
        .store
        .answer_question(&r("TCK-0001"), &r("q-000001"), "late")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("resolved"), "{}", err.message);
    assert!(
        err.message.contains(&r("question reopen q-000001")),
        "{}",
        err.message
    );
    let err = resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 2)
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("resolved"), "{}", err.message);
}

// --- reopen (TCK-0106) -----------------------------------------------------------

#[test]
fn reopen_keeps_the_answer_clears_approvals_and_stamps_revised() {
    let (_sb, resolved) = with_ticket();
    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("build it?", &["yes", "no"])]))
        .unwrap();
    resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 1)
        .unwrap();
    let answered = resolved
        .store
        .answer_question(&r("TCK-0001"), &r("q-000001"), "build the check")
        .unwrap();
    resolved
        .store
        .resolve_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();

    let reopened = resolved
        .store
        .reopen_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    assert_eq!(reopened.question.status, "answered");
    assert_eq!(
        reopened.question.answer_text.as_deref(),
        Some("build the check")
    );
    assert!(reopened.suggestions.iter().all(|s| !s.approved));
    let revised = reopened
        .question
        .revised_at
        .clone()
        .expect("revised stamped");
    assert!(revised > answered.question.answer_date.clone().unwrap());

    // The decision changes through the ordinary verbs, then resolves again;
    // the new answer is dated after the reopen.
    let rewritten = resolved
        .store
        .answer_question(&r("TCK-0001"), &r("q-000001"), "skip the check")
        .unwrap();
    assert!(rewritten.question.answer_date.clone().unwrap() > revised);
    let done = resolved
        .store
        .resolve_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    assert_eq!(done.question.status, "resolved");
    assert_eq!(done.question.answer_text.as_deref(), Some("skip the check"));
    assert_eq!(done.question.revised_at.as_deref(), Some(revised.as_str()));

    // A second reopen moves the stamp strictly forward.
    let again = resolved
        .store
        .reopen_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    assert!(again.question.revised_at.unwrap() > revised);
}

#[test]
fn reopen_of_an_approval_only_question_lands_open() {
    let (_sb, resolved) = with_ticket();
    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("pick", &["a", "b"])]))
        .unwrap();
    resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 2)
        .unwrap();
    resolved
        .store
        .resolve_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    let reopened = resolved
        .store
        .reopen_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    assert_eq!(reopened.question.status, "open");
    assert!(reopened.suggestions.iter().all(|s| !s.approved));
    assert_eq!(reopened.question.answer_text, None);
    // Back in the open loop: the open count sees it, and approve works again.
    assert_eq!(
        resolved
            .store
            .ticket_counts(&r("TCK-0001"))
            .unwrap()
            .open_questions,
        1
    );
    resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 1)
        .unwrap();
}

#[test]
fn reopen_refuses_unresolved_questions_and_deleted_tickets() {
    let (_sb, resolved) = with_ticket();
    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("q", &[])]))
        .unwrap();
    let err = resolved
        .store
        .reopen_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains("is open — only a resolved question can be reopened"),
        "{}",
        err.message
    );
    resolved
        .store
        .answer_question(&r("TCK-0001"), &r("q-000001"), "a")
        .unwrap();
    let err = resolved
        .store
        .reopen_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap_err();
    assert!(err.message.contains("is answered"), "{}", err.message);
    let unchanged = resolved
        .store
        .list_questions(&r("TCK-0001"), &QuestionFilter { status: None })
        .unwrap();
    assert_eq!(unchanged[0].question.revised_at, None, "no partial write");

    resolved
        .store
        .resolve_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    let err = resolved
        .store
        .reopen_question(&r("TCK-0001"), "q-999999")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    resolved.store.soft_delete_ticket(&r("TCK-0001")).unwrap();
    let err = resolved
        .store
        .reopen_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
}

#[test]
fn unknown_qid_is_not_found_and_deleted_tickets_refuse() {
    let (_sb, resolved) = with_ticket();
    let err = resolved
        .store
        .resolve_question(&r("TCK-0001"), "q-999999")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        err.message
            .contains(&r("question q-999999 not found on ticket TCK-0001")),
        "{}",
        err.message
    );

    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("q", &[])]))
        .unwrap();
    resolved.store.soft_delete_ticket(&r("TCK-0001")).unwrap();
    let refusals: Vec<TicketError> = [
        resolved
            .store
            .add_q(&r("TCK-0001"), &batch(&[("no", &[])]))
            .map(|_| ()),
        resolved
            .store
            .answer_question(&r("TCK-0001"), &r("q-000001"), "x")
            .map(|_| ()),
        resolved
            .store
            .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 1)
            .map(|_| ()),
        resolved
            .store
            .resolve_question(&r("TCK-0001"), &r("q-000001"))
            .map(|_| ()),
    ]
    .into_iter()
    .map(|result| result.unwrap_err())
    .collect();
    for err in refusals {
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(
            err.message.contains("is deleted") && err.message.contains("restore"),
            "{}",
            err.message
        );
    }
    // list still answers on the tombstoned ticket.
    let rows = resolved
        .store
        .list_questions(&r("TCK-0001"), &QuestionFilter::default())
        .unwrap();
    assert_eq!(rows.len(), 1);
}

// --- invariance ----------------------------------------------------------------

#[test]
fn question_ops_bump_modified_at_and_never_touch_hashes_or_revision() {
    let (sb, _resolved) = with_ticket();
    // Give the ticket content so the hashes are real values.
    {
        let mut resolved = sb.resolved();
        ticket::task::content_with(
            &mut resolved,
            &r("TCK-0001"),
            ticket::store::ContentTarget::Desc,
            ticket::task::ContentOp::Set,
            std::io::Cursor::new(b"body\n".to_vec()),
            false,
        )
        .unwrap();
    }
    let resolved = sb.resolved();
    let before = resolved.store.get_ticket(&r("TCK-0001")).unwrap().unwrap();
    assert_ne!(before.desc_hash, "");

    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("q1", &["a", "b"])]))
        .unwrap();
    resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 1)
        .unwrap();
    resolved
        .store
        .answer_question(&r("TCK-0001"), &r("q-000001"), "final answer")
        .unwrap();
    resolved
        .store
        .resolve_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    resolved
        .store
        .reopen_question(&r("TCK-0001"), &r("q-000001"))
        .unwrap();
    let after = resolved.store.get_ticket(&r("TCK-0001")).unwrap().unwrap();
    assert_eq!(after.desc_hash, before.desc_hash);
    assert_eq!(after.spec_hash, before.spec_hash);
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.description, before.description);
    assert!(after.modified_at > before.modified_at, "modified_at bumps");
}

// --- project-wide list (TCK-0027 inbox join) -------------------------------------

#[test]
fn project_list_joins_titles_filters_statuses_and_orders_oldest_first() {
    let (_sb, mut resolved) = with_ticket();
    create(&mut resolved, "Beta host");
    create(&mut resolved, "Gamma host");

    // q-000001 on TCK-0001 (answered via approve), q-000002 on TCK-0002
    // (open), q-000003 on TCK-0003 (resolved via answer+resolve).
    resolved
        .store
        .add_q(&r("TCK-0001"), &batch(&[("pick one", &["a", "b"])]))
        .unwrap();
    resolved
        .store
        .add_q(&r("TCK-0002"), &batch(&[("still open", &[])]))
        .unwrap();
    resolved
        .store
        .add_q(&r("TCK-0003"), &batch(&[("done already", &[])]))
        .unwrap();
    resolved
        .store
        .approve_suggestion(&r("TCK-0001"), &r("q-000001"), 1)
        .unwrap();
    resolved
        .store
        .answer_question(&r("TCK-0003"), &r("q-000003"), "went with none")
        .unwrap();
    resolved
        .store
        .resolve_question(&r("TCK-0003"), &r("q-000003"))
        .unwrap();

    // The inbox pair: open + answered, oldest first, titles joined, the
    // approved suggestion flag carried by the view.
    let inbox = resolved
        .store
        .list_questions_project(&["open", "answered"])
        .unwrap();
    let ids: Vec<&str> = inbox
        .iter()
        .map(|row| row.view.question.id.as_str())
        .collect();
    assert_eq!(ids, vec![r("q-000001"), r("q-000002")]);
    assert_eq!(inbox[0].view.question.ticket, r("TCK-0001"));
    assert_eq!(inbox[0].title, "Questions");
    assert!(inbox[0].view.suggestions[0].approved);
    assert!(!inbox[0].view.suggestions[1].approved);
    assert_eq!(inbox[1].view.question.ticket, r("TCK-0002"));
    assert_eq!(inbox[1].title, "Beta host");

    // Single status and the unfiltered mode.
    let resolved_only = resolved
        .store
        .list_questions_project(&["resolved"])
        .unwrap();
    assert_eq!(
        resolved_only
            .iter()
            .map(|row| row.view.question.id.as_str())
            .collect::<Vec<_>>(),
        vec![r("q-000003")]
    );
    assert_eq!(resolved_only[0].title, "Gamma host");
    assert_eq!(
        resolved_only[0].view.question.answer_text.as_deref(),
        Some("went with none")
    );
    let all = resolved.store.list_questions_project(&[]).unwrap();
    assert_eq!(all.len(), 3);

    // The soft-delete flag rides the join (TCK-0027 Run 2 F3): a
    // soft-deleted ticket's questions STAY listed (parity with the
    // ticket-scoped list) and their rows carry the deletion state.
    assert!(!inbox[0].ticket_deleted);
    assert!(!inbox[1].ticket_deleted);
    resolved.store.soft_delete_ticket(&r("TCK-0002")).unwrap();
    let after = resolved
        .store
        .list_questions_project(&["open", "answered"])
        .unwrap();
    assert_eq!(
        after
            .iter()
            .map(|row| row.view.question.id.as_str())
            .collect::<Vec<_>>(),
        vec![r("q-000001"), r("q-000002")],
        "a soft-deleted ticket's questions stay listed"
    );
    assert!(!after[0].ticket_deleted);
    assert!(
        after[1].ticket_deleted,
        "the deleted ticket's row is flagged"
    );

    // A project with no questions: no rows, no error.
    let (_empty_sb, empty) = with_ticket();
    assert!(empty.store.list_questions_project(&[]).unwrap().is_empty());
}

// --- TCK-y72z: the derived `decided` stamp -------------------------------------

/// The `at` of the latest event named `op` on `qid`.
fn last_at(resolved: &ResolvedProject, qid: &str, op: &str) -> String {
    resolved
        .store
        .discussion_events(&r("TCK-0001"))
        .unwrap()
        .into_iter()
        .filter(|event| event.id == qid && event.op.name() == op)
        .map(|event| event.at)
        .next_back()
        .expect("event present")
}

/// `decided_at` on the single-question view AND both list paths.
fn decided(resolved: &ResolvedProject, qid: &str) -> Option<String> {
    let ticket = r("TCK-0001");
    let listed = resolved
        .store
        .list_questions(&ticket, &QuestionFilter::default())
        .unwrap()
        .into_iter()
        .find(|view| view.question.id == qid)
        .unwrap()
        .question
        .decided_at;
    let project = resolved
        .store
        .list_questions_project(&[])
        .unwrap()
        .into_iter()
        .find(|row| row.view.question.id == qid)
        .unwrap()
        .view
        .question
        .decided_at;
    assert_eq!(listed, project, "the two list paths agree");
    listed
}

#[test]
fn decided_follows_the_latest_decision_event_and_nulls_while_open() {
    let (_sb, resolved) = with_ticket();
    let store = &resolved.store;
    let ticket = r("TCK-0001");
    let mut body = ticket::discussion::QuestionBody::plain(
        "which ones?".into(),
        vec!["a".into(), "b".into(), "c".into()],
    );
    body.multiple = true;
    let added = store
        .add_q(&ticket, &[NewQuestion { body }])
        .unwrap()
        .remove(0);
    let qid = added.question.id.clone();
    // add: open, null.
    assert_eq!(added.question.decided_at, None);
    assert_eq!(decided(&resolved, &qid), None);

    // approve only: the approve's `at` (the mutation's view carries it too).
    let view = store.approve_suggestion(&ticket, &qid, 1).unwrap();
    let approve_at = last_at(&resolved, &qid, "question.approve");
    assert_eq!(
        view.question.decided_at.as_deref(),
        Some(approve_at.as_str())
    );
    assert_eq!(decided(&resolved, &qid), Some(approve_at.clone()));

    // approve then answer: the later of the two (the answer).
    store.approve_suggestion(&ticket, &qid, 2).unwrap();
    let view = store.answer_question(&ticket, &qid, "a and b").unwrap();
    assert_eq!(view.question.decided_at, view.question.answer_date);
    assert!(view.question.decided_at.clone().unwrap() >= approve_at);

    // unapprove one of two: recomputed, still answered.
    let view = store.unapprove_suggestion(&ticket, &qid, Some(1)).unwrap();
    let unapprove_at = last_at(&resolved, &qid, "question.unapprove");
    assert_eq!(view.question.status, "answered");
    assert_eq!(
        view.question.decided_at.as_deref(),
        Some(unapprove_at.as_str())
    );

    // unapprove all: the answer keeps it answered, the stamp moves.
    let view = store.unapprove_suggestion(&ticket, &qid, None).unwrap();
    let all_at = last_at(&resolved, &qid, "question.unapprove");
    assert!(all_at >= unapprove_at);
    assert_eq!(view.question.decided_at.as_deref(), Some(all_at.as_str()));

    // unanswer with nothing left: open again, null.
    let view = store.unanswer_question(&ticket, &qid).unwrap();
    assert_eq!(view.question.status, "open");
    assert_eq!(view.question.decided_at, None);
    assert_eq!(decided(&resolved, &qid), None);

    // unanswer that leaves an approval: answered, the unanswer's `at`.
    store.approve_suggestion(&ticket, &qid, 3).unwrap();
    store.answer_question(&ticket, &qid, "c, noted").unwrap();
    let view = store.unanswer_question(&ticket, &qid).unwrap();
    let unanswer_at = last_at(&resolved, &qid, "question.unanswer");
    assert_eq!(view.question.status, "answered");
    assert_eq!(
        view.question.decided_at.as_deref(),
        Some(unanswer_at.as_str())
    );

    // resolve: not a decision event, the stamp is unchanged.
    let view = store.resolve_question(&ticket, &qid).unwrap();
    assert_eq!(view.question.status, "resolved");
    assert_eq!(
        view.question.decided_at.as_deref(),
        Some(unanswer_at.as_str())
    );
    assert_eq!(decided(&resolved, &qid), Some(unanswer_at.clone()));

    // reopen of an approval-only question lands open: null.
    let view = store.reopen_question(&ticket, &qid).unwrap();
    assert_eq!(view.question.status, "open");
    assert_eq!(view.question.decided_at, None);

    // reopen of an answered one stays answered: the latest decision's `at`
    // (the answer), not the reopen's.
    let view = store.answer_question(&ticket, &qid, "final").unwrap();
    let answer_at = view.question.answer_date.clone().unwrap();
    store.resolve_question(&ticket, &qid).unwrap();
    let view = store.reopen_question(&ticket, &qid).unwrap();
    assert_eq!(view.question.status, "answered");
    assert!(view.question.revised_at.clone().unwrap() > answer_at);
    assert_eq!(
        view.question.decided_at.as_deref(),
        Some(answer_at.as_str())
    );
    assert_eq!(decided(&resolved, &qid), Some(answer_at));
}
