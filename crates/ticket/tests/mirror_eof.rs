//! TCK-0040 integration: generated mirror files must survive
//! `git diff --check` — exactly one terminating newline, no blank line at
//! EOF, no trailing whitespace — across the representative shapes of all
//! three files: empty and populated descriptions (the bug: the separator
//! blank line after `# Description` used to land as a trailing blank when
//! the description was empty), empty and populated specs, and the
//! questions view in its placeholder, open/answered, and resolved forms.
//! The legacy-form test pins the round-trip: a pre-fix `ticket.md` (trailing
//! blank at EOF) still imports cleanly and converges to the corrected
//! bytes without a conflict.

use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

use ticket::mirror::regenerate_ticket;
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{ContentTarget, NewQuestion};
use ticket::task::{move_with, new_with};

/// A tempdir-backed project (registry + home), resolved fresh per call —
/// the mirror.rs Sandbox shape.
struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

fn sandbox() -> Sandbox {
    let home = tempdir().expect("home tempdir");
    let registry_dir = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let registry_path = registry_dir.path().join("projects.toml");
    let project_path = project.path().to_path_buf();
    let mut registry = Registry::at(&registry_path).expect("registry create");
    init_with(
        "TCK",
        Some(project_path.to_str().expect("utf8 path")),
        None,
        false,
        home.path(),
        &std::env::temp_dir(),
        &mut registry,
    )
    .expect("init");
    Sandbox {
        _home: home,
        _registry_dir: registry_dir,
        _project: project,
        registry_path,
        project_path,
    }
}

impl Sandbox {
    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).expect("registry load");
        resolve_with(None, &self.project_path, &registry).expect("resolve")
    }

    /// One named mirror file of a ticket, located by id prefix.
    fn mirror_file(&self, id: &str, name: &str) -> PathBuf {
        let dir = self.project_path.join("docs/tasks");
        std::fs::read_dir(&dir)
            .expect("task dir")
            .filter_map(Result::ok)
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{id}-"))
            })
            .unwrap_or_else(|| panic!("mirror dir for {id}"))
            .path()
            .join(name)
    }

    fn read(&self, id: &str, name: &str) -> Vec<u8> {
        std::fs::read(self.mirror_file(id, name)).unwrap_or_else(|err| panic!("read {name}: {err}"))
    }
}

/// `git diff --check`'s equivalent over one file's bytes: a non-empty file
/// ends on exactly one LF (no blank line at EOF) and no line ends in a
/// space, tab, or CR. An empty file (the empty-spec mirror) has no lines
/// and is trivially clean — git would flag a lone `\n` as a blank line at
/// EOF, so zero bytes is the only clean rendering of an empty document.
fn assert_diff_check_clean(bytes: &[u8], path: &str) {
    if bytes.is_empty() {
        return;
    }
    assert!(bytes.ends_with(b"\n"), "{path}: no newline at end of file");
    assert!(!bytes.ends_with(b"\n\n"), "{path}: new blank line at EOF");
    for (index, line) in bytes.split(|byte| *byte == b'\n').enumerate() {
        assert!(
            !line.ends_with(b" ") && !line.ends_with(b"\t") && !line.ends_with(b"\r"),
            "{path}:{}: trailing whitespace",
            index + 1
        );
    }
}

/// Assert every generated file of one ticket passes the whitespace check.
fn assert_mirror_clean(sb: &Sandbox, id: &str) {
    for name in ["ticket.md", "spec.md", "questions.md"] {
        let bytes = sb.read(id, name);
        assert_diff_check_clean(&bytes, &format!("{id}/{name}"));
    }
}

#[test]
fn empty_description_ends_at_the_heading() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_with(&mut resolved, "No body", TicketStatus::Todo, None, None)
        .expect("new")
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let id = id.as_str();

    // The fix's exact byte shape: the file ends at the heading plus the
    // single terminating newline (previously `# Description\n\n`, which
    // `git diff --check` reports as a new blank line at EOF).
    let ticket_md = sb.read(id, "ticket.md");
    assert!(
        ticket_md.ends_with(b"\n---\n\n# Description\n"),
        "ticket.md tail: {:?}",
        String::from_utf8_lossy(&ticket_md[ticket_md.len().saturating_sub(40)..])
    );

    // The empty spec is the 0-byte form (no lines, trivially clean) and
    // the questions view is the placeholder.
    assert!(sb.read(id, "spec.md").is_empty(), "empty spec is 0 bytes");
    let questions = sb.read(id, "questions.md");
    assert!(questions.starts_with(b"<!-- generated by ticket"));
    assert!(questions.ends_with(b"_None._\n"));
    assert_mirror_clean(&sb, id);
}

#[test]
fn populated_documents_terminate_once() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_with(&mut resolved, "With body", TicketStatus::Todo, None, None)
        .expect("new")
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let id = id.as_str();
    resolved
        .store
        .set_ticket_content(id, ContentTarget::Desc, "One line.\n\nAnother line.\n")
        .expect("desc");
    resolved
        .store
        .set_ticket_content(id, ContentTarget::Spec, "# Plan\n\nSteps.\n")
        .expect("spec");
    regenerate_ticket(&resolved, id).expect("regenerate");

    let ticket_md = sb.read(id, "ticket.md");
    assert!(ticket_md.ends_with(b"Another line.\n"));
    assert!(sb.read(id, "spec.md").ends_with(b"Steps.\n"));
    assert_mirror_clean(&sb, id);
}

#[test]
fn questions_view_terminates_once() {
    let sb = sandbox();
    let mut resolved = sb.resolved();

    // Ticket A: an open and an answered question and nothing after — the
    // last content is an answered block, the exact spot where a doubled
    // terminator would surface.
    let a = new_with(&mut resolved, "Questions A", TicketStatus::Todo, None, None)
        .expect("new A")
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let a = a.as_str();
    let added_a = resolved
        .store
        .add_questions(
            a,
            &[
                NewQuestion {
                    question: "Open question?".to_string(),
                    suggestions: vec!["Maybe".to_string()],
                },
                NewQuestion {
                    question: "Answered question?".to_string(),
                    suggestions: Vec::new(),
                },
            ],
        )
        .expect("questions A");
    resolved
        .store
        .answer_question(a, &added_a[1].question.id, "Yes.")
        .expect("answer");
    regenerate_ticket(&resolved, a).expect("regenerate A");
    let questions_a = sb.read(a, "questions.md");
    assert!(questions_a.ends_with(b"Yes.\n"));
    assert_mirror_clean(&sb, a);

    // Ticket B: all three states — the resolved list is the last section.
    let b = new_with(&mut resolved, "Questions B", TicketStatus::Todo, None, None)
        .expect("new B")
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let b = b.as_str();
    let added_b = resolved
        .store
        .add_questions(
            b,
            &[NewQuestion {
                question: "Done question?".to_string(),
                suggestions: Vec::new(),
            }],
        )
        .expect("questions B");
    resolved
        .store
        .answer_question(b, &added_b[0].question.id, "Also yes.")
        .expect("answer B");
    resolved
        .store
        .resolve_question(b, &added_b[0].question.id)
        .expect("resolve");
    regenerate_ticket(&resolved, b).expect("regenerate B");
    assert!(sb
        .read(b, "questions.md")
        .ends_with(format!("- {}\n", added_b[0].question.id).as_bytes()));
    assert_mirror_clean(&sb, b);
}

#[test]
fn legacy_trailing_blank_imports_and_converges() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_with(&mut resolved, "Legacy form", TicketStatus::Todo, None, None)
        .expect("new")
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let id = id.as_str();

    // Rewrite ticket.md in the pre-fix shape (the trailing blank line at
    // EOF the old renderer emitted for an empty description).
    let canonical = sb.read(id, "ticket.md");
    let mut legacy = canonical.clone();
    legacy.push(b'\n');
    std::fs::write(sb.mirror_file(id, "ticket.md"), &legacy).expect("write legacy");

    // A no-op mutation (same status) runs the import pass: the legacy file
    // parses, its empty description matches the database, and the pass
    // converges the file to the corrected bytes — never a conflict.
    let out = move_with(&mut resolved, id, TicketStatus::Todo).expect("no-op move");
    assert!(
        !out.markdown.contains("⚠"),
        "no drift warning expected: {}",
        out.markdown
    );
    assert_eq!(sb.read(id, "ticket.md"), canonical, "converged to the fix");
    assert_eq!(
        resolved.store.get_ticket(id).unwrap().unwrap().description,
        "",
        "the empty description round-trips"
    );
    assert_mirror_clean(&sb, id);
}
