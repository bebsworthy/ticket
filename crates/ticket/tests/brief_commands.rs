//! TCK-0064 in-process command tests for `ticket task <ID> brief` (the
//! `*_with` core over a hermetic Sandbox, the task_commands.rs pattern):
//! the content policy (empty desc placeholder, empty sections omitted,
//! answered quote verbatim, resolved collapsed, closed comments excluded)
//! and the refusal rules (deleted and unknown ids share the NotFound
//! envelope). The exact bytes are the golden files' job; these tests pin
//! the policy decisions the goldens cannot isolate.

use tempfile::{tempdir, TempDir};

use ticket::comments::Anchor;
use ticket::error::ErrorKind;
use ticket::model::{Priority, TicketStatus};
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{ContentTarget, LinkKind, NewQuestion};
use ticket::task::new_with;

// --- sandbox ------------------------------------------------------------------

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: std::path::PathBuf,
    project_path: std::path::PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let home = tempdir().unwrap();
        let registry_dir = tempdir().unwrap();
        let project = tempdir().unwrap();
        let registry_path = registry_dir.path().join("projects.toml");
        let project_path = project.path().to_path_buf();
        let mut registry = Registry::at(&registry_path).unwrap();
        init_with(
            "TCK",
            Some(project_path.to_str().unwrap()),
            None,
            false,
            home.path(),
            &std::env::temp_dir(),
            &mut registry,
        )
        .unwrap();
        Sandbox {
            _home: home,
            _registry_dir: registry_dir,
            _project: project,
            registry_path,
            project_path,
        }
    }

    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).unwrap();
        resolve_with(None, &self.project_path, &registry).unwrap()
    }
}

/// The one-ticket world: TCK-0001 (empty desc, empty spec, no relations,
/// no questions, no comments) — the minimal brief's subject.
fn minimal_ticket(sb: &Sandbox) {
    let mut resolved = sb.resolved();
    new_with(
        &mut resolved,
        "Bare minimal ticket",
        TicketStatus::Todo,
        None,
        None,
        Priority::None_,
    )
    .unwrap();
}

// --- content policy -------------------------------------------------------------

#[test]
fn empty_description_renders_the_inline_placeholder() {
    let sb = Sandbox::new();
    minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    let out = ticket::brief::brief_with(&mut resolved, "TCK-0001").unwrap();
    assert!(
        out.markdown.contains("## Description\n\n(no description)"),
        "{}",
        out.markdown
    );
}

#[test]
fn empty_spec_omits_the_section() {
    let sb = Sandbox::new();
    minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    let out = ticket::brief::brief_with(&mut resolved, "TCK-0001").unwrap();
    assert!(!out.markdown.contains("## Spec"), "{}", out.markdown);
}

#[test]
fn zero_questions_links_comments_omit_the_sections() {
    let sb = Sandbox::new();
    minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    let out = ticket::brief::brief_with(&mut resolved, "TCK-0001").unwrap();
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
    minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    resolved
        .store
        .add_questions(
            "TCK-0001",
            &[
                NewQuestion {
                    question: "Which way?".to_string(),
                    suggestions: vec!["Left".to_string()],
                },
                NewQuestion {
                    question: "Settled in review?".to_string(),
                    suggestions: vec![],
                },
            ],
        )
        .unwrap();
    resolved
        .store
        .answer_question("TCK-0001", "q-000001", "Left, always left.")
        .unwrap();
    resolved
        .store
        .answer_question("TCK-0001", "q-000002", "Settled: yes.")
        .unwrap();
    resolved
        .store
        .resolve_question("TCK-0001", "q-000002")
        .unwrap();
    let out = ticket::brief::brief_with(&mut resolved, "TCK-0001").unwrap();
    // The answered block keeps the question_block bytes, quote included.
    assert!(
        out.markdown.contains("## Answered questions"),
        "{}",
        out.markdown
    );
    assert!(out.markdown.contains("## q-000001 · answered"));
    assert!(out.markdown.contains("> **Answer** ("));
    assert!(out.markdown.contains("Left, always left."));
    // The resolved one collapses to the id line — no body.
    assert!(out.markdown.contains("resolved questions: q-000002"));
    assert!(!out.markdown.contains("Settled in review?"));
}

#[test]
fn links_render_inline_and_empty_kinds_are_omitted() {
    let sb = Sandbox::new();
    minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    new_with(
        &mut resolved,
        "The other end",
        TicketStatus::Todo,
        None,
        None,
        Priority::None_,
    )
    .unwrap();
    resolved
        .store
        .link_add("TCK-0001", LinkKind::Blocks, "TCK-0002")
        .unwrap();
    let out = ticket::brief::brief_with(&mut resolved, "TCK-0001").unwrap();
    assert!(out.markdown.contains("## Links"), "{}", out.markdown);
    assert!(out.markdown.contains("blocks: TCK-0002 (The other end)"));
    assert!(!out.markdown.contains("blocked-by:"));
    assert!(!out.markdown.contains("related:"));
}

#[test]
fn open_comments_render_and_closed_do_not() {
    let sb = Sandbox::new();
    minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    resolved
        .store
        .set_ticket_content(
            "TCK-0001",
            ContentTarget::Desc,
            "One two three four five.\n",
        )
        .unwrap();
    resolved
        .store
        .add_comment(
            "TCK-0001",
            ContentTarget::Desc,
            Anchor { line: 1, char: 1 },
            Anchor { line: 1, char: 4 },
            None,
            "is three right?",
        )
        .unwrap();
    resolved
        .store
        .add_comment(
            "TCK-0001",
            ContentTarget::Desc,
            Anchor { line: 1, char: 5 },
            Anchor { line: 1, char: 9 },
            None,
            "four is fine",
        )
        .unwrap();
    resolved
        .store
        .set_comment_status("TCK-0001", "c-000002", false)
        .unwrap();
    let out = ticket::brief::brief_with(&mut resolved, "TCK-0001").unwrap();
    assert!(
        out.markdown.contains("## Open comments"),
        "{}",
        out.markdown
    );
    assert!(out.markdown.contains("is three right?"));
    assert!(!out.markdown.contains("four is fine"), "{}", out.markdown);
}

// --- refusals -------------------------------------------------------------------

#[test]
fn deleted_ticket_refuses_with_the_not_found_envelope() {
    let sb = Sandbox::new();
    minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    resolved.store.soft_delete_ticket("TCK-0001").unwrap();
    let err = ticket::brief::brief_with(&mut resolved, "TCK-0001").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn unknown_id_refuses_with_the_not_found_envelope() {
    let sb = Sandbox::new();
    minimal_ticket(&sb);
    let mut resolved = sb.resolved();
    let err = ticket::brief::brief_with(&mut resolved, "TCK-9999").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

// --- determinism ----------------------------------------------------------------

#[test]
fn two_runs_are_byte_identical() {
    let sb = Sandbox::new();
    minimal_ticket(&sb);
    let mut first = sb.resolved();
    let mut second = sb.resolved();
    let a = ticket::brief::brief_with(&mut first, "TCK-0001").unwrap();
    let b = ticket::brief::brief_with(&mut second, "TCK-0001").unwrap();
    assert_eq!(a.markdown, b.markdown);
    assert_eq!(a.data.to_string(), b.data.to_string());
}
