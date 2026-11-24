//! TCK-0064 in-process command tests for `ticket task <ID> brief` (the
//! `*_with` core over a hermetic Sandbox, the task_commands.rs pattern):
//! the content policy (empty desc placeholder, empty sections omitted,
//! answered quote verbatim, resolved collapsed, closed comments excluded)
//! and the refusal rules (deleted and unknown ids share the NotFound
//! envelope). The exact bytes are the golden files' job; these tests pin
//! the policy decisions the goldens cannot isolate.

use crate::common;
use common::Sandbox;

use ticket::comments::Anchor;
use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::project::resolution::ResolvedProject;
use ticket::store::{ContentTarget, LinkKind, NewQuestion};
use ticket::task::new_with;

// --- sandbox ------------------------------------------------------------------

/// The one-ticket world: one ticket (its id returned; empty desc, empty spec, no relations,
/// no questions, no comments) — the minimal brief's subject.
fn minimal_ticket(sb: &Sandbox) -> String {
    let mut resolved = sb.resolved();
    let out = new_with(
        &mut resolved,
        "Bare minimal ticket",
        TicketStatus::Todo,
        None,
        None,
    )
    .unwrap();
    out.data["id"].as_str().unwrap().to_string()
}

// --- content policy -------------------------------------------------------------

#[test]
fn empty_description_renders_the_inline_placeholder() {
    let sb = Sandbox::new();
    let t = minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    let out = ticket::brief::brief_with(&mut resolved, &t).unwrap();
    assert!(
        out.markdown.contains("## Description\n\n(no description)"),
        "{}",
        out.markdown
    );
}

#[test]
fn empty_spec_omits_the_section() {
    let sb = Sandbox::new();
    let t = minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    let out = ticket::brief::brief_with(&mut resolved, &t).unwrap();
    assert!(!out.markdown.contains("## Spec"), "{}", out.markdown);
}

#[test]
fn zero_questions_links_comments_omit_the_sections() {
    let sb = Sandbox::new();
    let t = minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    let out = ticket::brief::brief_with(&mut resolved, &t).unwrap();
    for absent in [
        "## Open questions",
        "## Answered questions",
        "resolved questions:",
        "## Links",
        "## Open comments",
    ] {
        assert!(!out.markdown.contains(absent), "unexpected {absent}");
    }
    // The footer is NEVER optional.
    assert!(out.markdown.contains("## Reporting back"));
}

#[test]
fn answered_question_renders_the_answer_quote_and_resolved_collapses() {
    let sb = Sandbox::new();
    let t = minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    let added = resolved
        .store
        .add_questions(
            &t,
            &[
                NewQuestion {
                    body: ticket::discussion::QuestionBody::plain(
                        "Which way?".to_string(),
                        vec!["Left".to_string()],
                    ),
                },
                NewQuestion {
                    body: ticket::discussion::QuestionBody::plain(
                        "Settled in review?".to_string(),
                        vec![],
                    ),
                },
            ],
        )
        .unwrap();
    let (q1, q2) = (added[0].question.id.clone(), added[1].question.id.clone());
    resolved
        .store
        .answer_question(&t, &q1, "Left, always left.")
        .unwrap();
    resolved
        .store
        .answer_question(&t, &q2, "Settled: yes.")
        .unwrap();
    resolved.store.resolve_question(&t, &q2).unwrap();
    let out = ticket::brief::brief_with(&mut resolved, &t).unwrap();
    // The answered block keeps the question_block bytes, quote included.
    assert!(
        out.markdown.contains("## Answered questions"),
        "{}",
        out.markdown
    );
    assert!(out.markdown.contains(&format!("## {q1} · answered")));
    assert!(out.markdown.contains("> **Answer** ("));
    assert!(out.markdown.contains("Left, always left."));
    // The resolved one collapses to the id line — no body.
    assert!(out.markdown.contains(&format!("resolved questions: {q2}")));
    assert!(!out.markdown.contains("Settled in review?"));
}

#[test]
fn links_render_inline_and_empty_kinds_are_omitted() {
    let sb = Sandbox::new();
    let t = minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    let other = new_with(
        &mut resolved,
        "The other end",
        TicketStatus::Todo,
        None,
        None,
    )
    .unwrap();
    let other = other.data["id"].as_str().unwrap().to_string();
    resolved
        .store
        .link_add(&t, LinkKind::Blocks, &other)
        .unwrap();
    let out = ticket::brief::brief_with(&mut resolved, &t).unwrap();
    assert!(out.markdown.contains("## Links"), "{}", out.markdown);
    assert!(out
        .markdown
        .contains(&format!("blocks: {other} (The other end)")));
    assert!(!out.markdown.contains("blocked-by:"));
    assert!(!out.markdown.contains("related:"));
}

#[test]
fn open_comments_render_and_closed_do_not() {
    let sb = Sandbox::new();
    let t = minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    resolved
        .store
        .set_ticket_content(&t, ContentTarget::Desc, "One two three four five.\n")
        .unwrap();
    resolved
        .store
        .add_comment(
            &t,
            ContentTarget::Desc,
            Anchor { line: 1, char: 1 },
            Anchor { line: 1, char: 4 },
            None,
            "is three right?",
        )
        .unwrap();
    let (second, _) = resolved
        .store
        .add_comment(
            &t,
            ContentTarget::Desc,
            Anchor { line: 1, char: 5 },
            Anchor { line: 1, char: 9 },
            None,
            "four is fine",
        )
        .unwrap();
    resolved
        .store
        .set_comment_status(&t, &second.id, false)
        .unwrap();
    let out = ticket::brief::brief_with(&mut resolved, &t).unwrap();
    assert!(
        out.markdown.contains("## Open comments"),
        "{}",
        out.markdown
    );
    assert!(out.markdown.contains("is three right?"));
    assert!(!out.markdown.contains("four is fine"), "{}", out.markdown);
}

// --- reports (TCK-3ejs) ----------------------------------------------------------

const REPORTS: &str = "## Reports from linked tickets";

fn ticket_titled(resolved: &mut ResolvedProject, title: &str) -> String {
    let out = new_with(resolved, title, TicketStatus::Todo, None, None).unwrap();
    out.data["id"].as_str().unwrap().to_string()
}

fn report(resolved: &mut ResolvedProject, id: &str, text: &str) {
    resolved
        .store
        .set_ticket_content(id, ContentTarget::Report, text)
        .unwrap();
}

/// A ticket blocked by a new one whose report is `text`.
fn blocked_by_reported(resolved: &mut ResolvedProject, id: &str, text: &str) -> String {
    let blocker = ticket_titled(resolved, "Blocker");
    report(resolved, &blocker, text);
    resolved
        .store
        .link_add(id, LinkKind::BlockedBy, &blocker)
        .unwrap();
    blocker
}

fn brief(resolved: &mut ResolvedProject, id: &str) -> String {
    ticket::brief::brief_with(resolved, id).unwrap().markdown
}

/// The `## Reports from linked tickets` section, up to `## Links`.
fn reports_section(brief: &str) -> &str {
    let start = brief.find(REPORTS).unwrap_or_else(|| panic!("{brief}"));
    let len = brief[start..].find("\n\n## Links").expect("links follow");
    &brief[start..start + len]
}

#[test]
fn own_report_follows_the_spec_whole() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t = ticket_titled(&mut resolved, "Reported");
    assert!(!brief(&mut resolved, &t).contains("## Report\n"));
    let long = format!("## Left out\n{}\n", "x".repeat(20_000));
    report(&mut resolved, &t, &long);
    resolved
        .store
        .set_ticket_content(&t, ContentTarget::Spec, "The plan.\n")
        .unwrap();
    let text = brief(&mut resolved, &t);
    assert!(text.contains(&format!("## Spec\n\nThe plan.\n\n## Report\n\n{long}")));
    assert!(!text.contains(REPORTS), "{text}");
}

/// Blockers in any status, then children, each once; not the deleted, the
/// unreported, or tickets linked any other way.
#[test]
fn linked_reports_are_those_of_live_blockers_then_children() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t = ticket_titled(&mut resolved, "Subject");
    let mut blockers: Vec<String> = ["One.", "Two."]
        .iter()
        .map(|text| blocked_by_reported(&mut resolved, &t, text))
        .collect();
    // Ids are random, so the list is in id order, not in the order above.
    blockers.sort();
    for (blocker, status) in blockers
        .iter()
        .zip([TicketStatus::Done, TicketStatus::Canceled])
    {
        ticket::task::move_with(&mut resolved, blocker, status).unwrap();
    }
    blocked_by_reported(&mut resolved, &t, "");
    let gone = blocked_by_reported(&mut resolved, &t, "DELETED");
    let gone_child = ticket_titled(&mut resolved, "Gone child");
    report(&mut resolved, &gone_child, "DELETED");
    let child = ticket_titled(&mut resolved, "Child");
    report(&mut resolved, &child, "Three.");
    for child in [&child, &gone_child, &blockers[1]] {
        resolved.store.parent_set(child, &t).unwrap();
    }
    for gone in [&gone, &gone_child] {
        resolved.store.soft_delete_ticket(gone).unwrap();
    }
    let (parent, blocks, related) = (
        ticket_titled(&mut resolved, "Parent"),
        ticket_titled(&mut resolved, "Blocks"),
        ticket_titled(&mut resolved, "Related"),
    );
    resolved.store.parent_set(&t, &parent).unwrap();
    for (kind, other) in [(LinkKind::Blocks, &blocks), (LinkKind::Related, &related)] {
        resolved.store.link_add(&t, kind, other).unwrap();
    }
    for other in [&parent, &blocks, &related] {
        report(&mut resolved, other, "ELSEWHERE");
    }
    let text = brief(&mut resolved, &t);
    assert!(
        !text.contains("DELETED") && !text.contains("ELSEWHERE"),
        "{text}"
    );
    let found: Vec<&str> = reports_section(&text)
        .lines()
        .filter(|line| line.starts_with("### "))
        .collect();
    assert_eq!(
        found,
        [
            format!("### {} · Blocker · done", blockers[0]),
            format!("### {} · Blocker · canceled", blockers[1]),
            format!("### {child} · Child · todo"),
        ]
    );
    assert!(text.find("## Parent").unwrap() < text.find(REPORTS).unwrap());
}

#[test]
fn a_linked_report_is_its_result_and_decisions_or_the_whole() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let cases = [
        (
            "intro\n\n## Result\nA.\n\n## Left out\nNo.\n\n## Decisions\n### X\nY.\n",
            "## Result\nA.\n\n## Decisions\n### X\nY.",
        ),
        (
            "Just a line.\n\n## Checked\nAll.\n",
            "Just a line.\n\n## Checked\nAll.",
        ),
    ];
    for (written, shown) in cases {
        let t = ticket_titled(&mut resolved, "Subject");
        let blocker = blocked_by_reported(&mut resolved, &t, written);
        assert_eq!(
            reports_section(&brief(&mut resolved, &t)),
            format!("{REPORTS}\n\n### {blocker} · Blocker · todo\n\n{shown}")
        );
    }
}

/// 4,000 characters (not bytes) per ticket; from the ticket that takes the
/// sum past 12,000 on, a line each.
#[test]
fn linked_reports_are_capped() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let t = ticket_titled(&mut resolved, "Subject");
    let children: Vec<String> = [4_001, 3_000, 4_000, 1_000, 1, 1]
        .iter()
        .map(|length| {
            let child = ticket_titled(&mut resolved, "Child");
            report(&mut resolved, &child, &"é".repeat(*length));
            resolved.store.parent_set(&child, &t).unwrap();
            child
        })
        .collect();
    // One second can hold all six: fix the order.
    for (second, child) in children.iter().enumerate() {
        let sql = format!(
            "UPDATE tickets SET created_at = '2026-11-24T10:00:0{second}Z' WHERE id = '{child}'"
        );
        resolved.store.conn().execute(&sql, ()).unwrap();
    }
    let mut expected = REPORTS.to_string();
    for (child, (length, tail)) in children.iter().zip([
        (4_000, "\n\n… (truncated)"),
        (3_000, ""),
        (4_000, ""),
        (1_000, ""),
    ]) {
        expected.push_str(&format!(
            "\n\n### {child} · Child · todo\n\n{}{tail}",
            "é".repeat(length)
        ));
    }
    for child in &children[4..] {
        expected.push_str(&format!("\n\n- {child}: ticket task {child} report get"));
    }
    assert_eq!(reports_section(&brief(&mut resolved, &t)), expected);
}

// --- refusals -------------------------------------------------------------------

#[test]
fn deleted_ticket_refuses_with_the_not_found_envelope() {
    let sb = Sandbox::new();
    let t = minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    resolved.store.soft_delete_ticket(&t).unwrap();
    let err = ticket::brief::brief_with(&mut resolved, &t).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn unknown_id_refuses_with_the_not_found_envelope() {
    let sb = Sandbox::new();
    minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    let err = ticket::brief::brief_with(&mut resolved, "TCK-zzzz").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

// --- determinism ----------------------------------------------------------------

#[test]
fn two_runs_are_byte_identical() {
    let sb = Sandbox::new();
    let t = minimal_ticket(&sb);
    let mut first = sb.resolved();
    let mut second = sb.resolved();
    let a = ticket::brief::brief_with(&mut first, &t).unwrap();
    let b = ticket::brief::brief_with(&mut second, &t).unwrap();
    assert_eq!(a.markdown, b.markdown);
    assert_eq!(a.data.to_string(), b.data.to_string());
}
