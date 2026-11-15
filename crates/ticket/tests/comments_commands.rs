//! TCK-0013 in-process command tests (everything injected): `comment add`
//! output (the rendered block, byte-exact), the `--src-text` mismatch hint
//! (extraction wins, exit-neutral), the empty-stdin guard, the list table +
//! `--json` shapes, the close/reopen one-liner, edit (`--text` and stdin),
//! remove visibility, soft-deleted refusal, and unknown-cid NotFound. The
//! anchor validation matrix itself lives in `comments_store.rs` (it pins the
//! store seam); these pin the command layer's outputs.

use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

use ticket::comments::{edit_with, list_with, remove_with, set_status_with};
use ticket::error::ErrorKind;
use ticket::hashes::doc_hash;
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::ContentTarget;
use ticket::task::{content_with, new_with, ContentOp};

// --- sandbox ------------------------------------------------------------------

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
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

    /// Fresh resolved project with one live ticket `TCK-0001` carrying the
    /// given description.
    fn with_desc(desc: &str) -> (Sandbox, ResolvedProject) {
        let sb = Sandbox::new();
        let mut resolved = sb.resolved();
        let out = new_with(&mut resolved, "Anchors", TicketStatus::Todo, None, None).unwrap();
        let id = out.data["id"].as_str().unwrap().to_string();
        TICKET.with(|cell| *cell.borrow_mut() = id);
        content_with(
            &mut resolved,
            &r("TCK-0001"),
            ContentTarget::Desc,
            ContentOp::Set,
            std::io::Cursor::new(desc.as_bytes().to_vec()),
            false,
        )
        .unwrap();
        (sb, resolved)
    }
}

const DOC: &str = "alpha beta\n\ngamma delta\n";

thread_local! {
    /// TCK-0128: the real (hash) id of this test's ticket — `with_desc`
    /// records it; `TCK-0001` in the tests is its placeholder.
    static TICKET: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

thread_local! {
    /// TCK-0131: the real (random) comment ids, creation order — `c-000001`
    /// in the tests is the first one's placeholder.
    static COMMENTS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `text` with the placeholders `TCK-0001` and `c-00000N` replaced by the
/// real ids.
fn r(text: &str) -> String {
    let mut out = TICKET.with(|id| text.replace("TCK-0001", &id.borrow()));
    COMMENTS.with(|ids| {
        for (index, real) in ids.borrow().iter().enumerate() {
            out = out.replace(&format!("c-{:06}", index + 1), real);
        }
    });
    out
}

/// The `comment add` core, learning the new id (TCK-0131: ids are random).
fn add_with(
    resolved: &mut ResolvedProject,
    id: &str,
    target: &str,
    from: &str,
    to: &str,
    src_hint: Option<&str>,
    text: &str,
) -> Result<ticket::envelope::Output, ticket::error::TicketError> {
    let out = ticket::comments::add_with(resolved, id, target, from, to, src_hint, text);
    if let Ok(out) = &out {
        let id = out.data["id"].as_str().unwrap().to_string();
        COMMENTS.with(|ids| ids.borrow_mut().push(id));
    }
    out
}

// --- add ----------------------------------------------------------------------

#[test]
fn add_prints_the_rendered_comment_block() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    let out = add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C6",
        None,
        "First remark",
    )
    .unwrap();
    // TCK-0131: the new (random) id alone on line 1, then the byte-exact
    // block: quote line (two spaces before the paren), body with `  · open
    // · ` and the header datetime form. The date is clock-derived, so pin
    // the quote line exactly and the body's fixed shape.
    let hash4 = &doc_hash(DOC)[..4];
    let expected_quote = format!("> \"alpha\"  (L1-C1 → L1-C6 · @{hash4} · drifted=false)");
    let mut lines = out.markdown.split('\n');
    assert_eq!(lines.next(), Some(r("c-000001").as_str()));
    assert_eq!(lines.next(), Some(expected_quote.as_str()));
    assert_eq!(lines.next(), Some(""));
    let body = lines.next().unwrap();
    assert!(
        body.starts_with("First remark  · open · 2")
            && body.len() == "First remark  · open · ".len() + 16,
        "body line: {body:?}"
    );
    // JSON: the SPEC §4.2 view with read-time drifted=false.
    assert_eq!(out.data["id"], r("c-000001"));
    assert_eq!(out.data["from"], "L1-C1");
    assert_eq!(out.data["to"], "L1-C6");
    assert_eq!(out.data["src_text"], "alpha");
    assert_eq!(out.data["target_revision"], doc_hash(DOC));
    assert_eq!(out.data["drifted"], false);
    assert!(out.data.get("from_lc").is_none());
    // No hint, no warning: a clean add.
    assert!(out.hints.is_empty());
    assert!(out.data.get("warning").is_none());
}

#[test]
fn add_src_text_mismatch_warns_and_extraction_wins() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    let out = add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C6",
        Some("wrong hint"),
        "remark",
    )
    .unwrap();
    // The extracted value won and renders.
    assert!(out.markdown.contains("> \"alpha\"  ("));
    // The mismatch rides the hint channel (stderr, exit-neutral) — NOT the
    // warnings channel, which would exit 2.
    assert_eq!(out.hints.len(), 1);
    assert!(
        out.hints[0].contains("--src-text does not match the extracted anchor text"),
        "{}",
        out.hints[0]
    );
    assert!(!out.needs_attention_code(), "exit-neutral");
    assert_eq!(out.data["warning"], out.hints[0]);
    // A matching hint stays silent.
    let out = add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C6",
        Some("alpha"),
        "remark",
    )
    .unwrap();
    assert!(out.hints.is_empty());
}

#[test]
fn add_rejects_empty_text_bad_anchors_and_bad_targets() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    for text in ["", "   \n  "] {
        let err = add_with(
            &mut resolved,
            &r("TCK-0001"),
            "desc",
            "L1-C1",
            "L1-C2",
            None,
            text,
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(
            err.message.contains("empty comment text"),
            "{}",
            err.message
        );
    }
    let err = add_with(
        &mut resolved,
        &r("TCK-0001"),
        "title",
        "L1-C1",
        "L1-C2",
        None,
        "x",
    )
    .unwrap_err();
    assert!(
        err.message.contains("must be one of desc|spec"),
        "{}",
        err.message
    );
    for raw in ["1-1", "L1", "L1-C", "nope"] {
        let err = add_with(
            &mut resolved,
            &r("TCK-0001"),
            "desc",
            raw,
            "L1-C2",
            None,
            "x",
        )
        .unwrap_err();
        assert!(
            err.message.contains("is not a line-char position"),
            "{raw}: {}",
            err.message
        );
    }
    // Real-bounds errors flow through the command layer too.
    let err = add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L9-C1",
        "L9-C2",
        None,
        "x",
    )
    .unwrap_err();
    assert!(
        err.message.contains("--from L9-C1: line 9 is out of range")
            && err.message.contains("1..=3"),
        "{}",
        err.message
    );
}

#[test]
fn add_trims_only_the_trailing_stdin_newline() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    // `echo`/heredoc piping appends one newline: stored text drops it.
    let out = add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C2",
        None,
        "piped remark\n",
    )
    .unwrap();
    assert!(
        out.markdown.contains("piped remark  · open · "),
        "{}",
        out.markdown
    );
    assert_eq!(out.data["text"], "piped remark");
    // Interior newlines are content and survive.
    let out = add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C2",
        None,
        "first line\nsecond line\n",
    )
    .unwrap();
    assert_eq!(out.data["text"], "first line\nsecond line");
    // Whitespace-only is still the empty-input error.
    for text in ["\n", "  \n ", "\n\n"] {
        let err = add_with(
            &mut resolved,
            &r("TCK-0001"),
            "desc",
            "L1-C1",
            "L1-C2",
            None,
            text,
        )
        .unwrap_err();
        assert!(err.message.contains("empty comment text"), "{text:?}");
    }
}

// --- list ---------------------------------------------------------------------

#[test]
fn list_renders_the_compact_table() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C6",
        None,
        "short text",
    )
    .unwrap();
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "spec",
        "L1-C1",
        "L1-C1",
        None,
        "second remark",
    )
    .unwrap_err(); // spec is empty — refused, not listed
    set_status_with(&mut resolved, &r("TCK-0001"), &r("c-000001"), false).unwrap();
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L3-C1",
        "L3-C6",
        None,
        "third",
    )
    .unwrap();

    let out = list_with(&mut resolved, &r("TCK-0001"), None, None, false).unwrap();
    assert_eq!(
        out.markdown,
        r(
            "| ID | Target | Range | Status | Text |\n|---|---|---|---|---|\n\
         | c-000001 | desc | L1-C1 → L1-C6 | closed | short text |\n\
         | c-000002 | desc | L3-C1 → L3-C6 | open | third |"
        )
    );
    // Filters.
    let open = list_with(&mut resolved, &r("TCK-0001"), None, Some("open"), false).unwrap();
    assert!(open.markdown.contains(&r("c-000002")) && !open.markdown.contains(&r("c-000001")));
    let closed = list_with(&mut resolved, &r("TCK-0001"), None, Some("closed"), false).unwrap();
    assert!(closed.markdown.contains(&r("c-000001")) && !closed.markdown.contains(&r("c-000002")));
    let desc = list_with(
        &mut resolved,
        &r("TCK-0001"),
        Some("desc"),
        Some("all"),
        false,
    )
    .unwrap();
    assert_eq!(desc.markdown.matches("| c-").count(), 2);
    // Invalid filter words are Invalid.
    let err = list_with(&mut resolved, &r("TCK-0001"), None, Some("bogus"), false).unwrap_err();
    assert!(
        err.message.contains("must be one of open|closed|all"),
        "{}",
        err.message
    );
    let err = list_with(&mut resolved, &r("TCK-0001"), Some("title"), None, false).unwrap_err();
    assert!(err.message.contains("must be one of desc|spec"));
}

#[test]
fn list_previews_truncate_at_50_chars_and_flatten_newlines() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    let long = "x".repeat(60);
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C2",
        None,
        &long,
    )
    .unwrap();
    let out = list_with(&mut resolved, &r("TCK-0001"), None, None, false).unwrap();
    assert!(
        out.markdown.contains(&format!("| {}… |", "x".repeat(50))),
        "{}",
        out.markdown
    );
    let multiline = "line one\nline two";
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C2",
        None,
        multiline,
    )
    .unwrap();
    let out = list_with(&mut resolved, &r("TCK-0001"), None, None, false).unwrap();
    assert!(
        out.markdown.contains("| line one line two |"),
        "{}",
        out.markdown
    );
}

#[test]
fn list_json_carries_full_rows_and_the_all_flag() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C6",
        None,
        "one",
    )
    .unwrap();
    let out = list_with(&mut resolved, &r("TCK-0001"), None, None, false).unwrap();
    assert_eq!(out.data["total"], 1);
    assert_eq!(out.data["shown"], 1);
    assert_eq!(out.data["rows"][0]["text"], "one");
    remove_with(&mut resolved, &r("TCK-0001"), &r("c-000001")).unwrap();
    let out = list_with(&mut resolved, &r("TCK-0001"), None, None, false).unwrap();
    assert_eq!(out.data["total"], 0, "removed hidden by default");
    let out = list_with(&mut resolved, &r("TCK-0001"), None, None, true).unwrap();
    assert_eq!(out.data["total"], 1, "--all shows the tombstone");
    assert!(out.data["rows"][0].get("deleted_at").is_some());
}

// --- lifecycle -----------------------------------------------------------------

#[test]
fn close_reopen_print_the_one_line_summary() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C6",
        None,
        "x",
    )
    .unwrap();
    let out = set_status_with(&mut resolved, &r("TCK-0001"), &r("c-000001"), false).unwrap();
    assert_eq!(out.markdown, r("c-000001 closed (desc @L1-C1→L1-C6)"));
    let err = set_status_with(&mut resolved, &r("TCK-0001"), &r("c-000001"), false).unwrap_err();
    assert!(err.message.contains("already closed"));
    let out = set_status_with(&mut resolved, &r("TCK-0001"), &r("c-000001"), true).unwrap();
    assert_eq!(out.markdown, r("c-000001 reopened (desc @L1-C1→L1-C6)"));
    let err = set_status_with(&mut resolved, &r("TCK-0001"), &r("c-000001"), true).unwrap_err();
    assert!(err.message.contains("already reopened"));
}

#[test]
fn edit_rewrites_text_and_touches_the_date() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C6",
        None,
        "first",
    )
    .unwrap();
    let before = list_with(&mut resolved, &r("TCK-0001"), None, None, false)
        .unwrap()
        .data["rows"][0]["date"]
        .as_str()
        .unwrap()
        .to_string();
    let out = edit_with(&mut resolved, &r("TCK-0001"), &r("c-000001"), "rewritten").unwrap();
    assert!(out.markdown.contains("rewritten  · open · "));
    let after = list_with(&mut resolved, &r("TCK-0001"), None, None, false)
        .unwrap()
        .data["rows"][0]["date"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(after >= before, "date = last touch ({before} -> {after})");
    let err = edit_with(&mut resolved, &r("TCK-0001"), &r("c-000001"), "  ").unwrap_err();
    assert!(err.message.contains("empty comment text"));
}

#[test]
fn remove_prints_one_line_and_hides_the_comment() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C6",
        None,
        "x",
    )
    .unwrap();
    let out = remove_with(&mut resolved, &r("TCK-0001"), &r("c-000001")).unwrap();
    assert_eq!(out.markdown, r("c-000001 removed (desc @L1-C1→L1-C6)"));
    assert!(out.data["deleted_at"].is_string());
    let show = ticket::task::show_with(&mut resolved, &r("TCK-0001")).unwrap();
    assert!(!show.markdown.contains("## Comments on"));
    assert!(show.markdown.contains("open comments: 0"));
}

// --- guards --------------------------------------------------------------------

#[test]
fn soft_deleted_ticket_refuses_comment_ops_but_lists() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C6",
        None,
        "x",
    )
    .unwrap();
    let mut reader = || Ok(String::new());
    ticket::task::delete_with(
        &mut resolved,
        &r("TCK-0001"),
        false,
        false,
        false,
        &mut reader,
    )
    .ok();
    let err = add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C2",
        None,
        "y",
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("is deleted") && err.message.contains("restore"),
        "{}",
        err.message
    );
    let err = set_status_with(&mut resolved, &r("TCK-0001"), &r("c-000001"), false).unwrap_err();
    assert!(err.message.contains("restore"));
    let err = edit_with(&mut resolved, &r("TCK-0001"), &r("c-000001"), "x").unwrap_err();
    assert!(
        err.message.contains("is deleted") && err.message.contains("restore"),
        "{}",
        err.message
    );
    let err = remove_with(&mut resolved, &r("TCK-0001"), &r("c-000001")).unwrap_err();
    assert!(
        err.message.contains("is deleted") && err.message.contains("restore"),
        "{}",
        err.message
    );
    // list still answers on the tombstoned ticket.
    let out = list_with(&mut resolved, &r("TCK-0001"), None, None, false).unwrap();
    assert_eq!(out.data["total"], 1);
}

#[test]
fn unknown_cid_is_not_found() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    let err = set_status_with(&mut resolved, &r("TCK-0001"), "c-999999", false).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        err.message
            .contains(&r("comment c-999999 not found on ticket TCK-0001")),
        "{}",
        err.message
    );
    let err = remove_with(&mut resolved, &r("TCK-0001"), "c-999999").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    let err = add_with(
        &mut resolved,
        "TCK-0042",
        "desc",
        "L1-C1",
        "L1-C1",
        None,
        "x",
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        err.message.contains("ticket TCK-0042 not found"),
        "{}",
        err.message
    );
    let err = list_with(&mut resolved, &r("TCK-0001"), None, Some("bogus"), false).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("must be one of open|closed|all"),
        "{}",
        err.message
    );
}

#[test]
fn drift_renders_without_quote_or_range() {
    let (_sb, mut resolved) = Sandbox::with_desc(DOC);
    add_with(
        &mut resolved,
        &r("TCK-0001"),
        "desc",
        "L1-C1",
        "L1-C6",
        None,
        "anchored remark",
    )
    .unwrap();
    // Move the document: the pinned revision goes stale → drifted.
    content_with(
        &mut resolved,
        &r("TCK-0001"),
        ContentTarget::Desc,
        ContentOp::Set,
        std::io::Cursor::new(b"totally different\n".to_vec()),
        false,
    )
    .unwrap();
    let show = ticket::task::show_with(&mut resolved, &r("TCK-0001")).unwrap();
    assert!(show.markdown.contains("## Comments on description"));
    assert!(
        show.markdown.contains("(drifted · @"),
        "range replaced by the drifted marker: {}",
        show.markdown
    );
    assert!(!show.markdown.contains("→ L1-C6"), "no stale range shown");
    assert!(!show.markdown.contains("> \""), "no quote when drifted");
    assert!(show.markdown.contains("anchored remark  · open · "));
    // JSON: drifted=true, read time.
    let drifted = &show.data["comments"][0];
    assert_eq!(drifted["drifted"], true);
    // The list table keeps the STORED range (a listing, not a render).
    let list = list_with(&mut resolved, &r("TCK-0001"), None, None, false).unwrap();
    assert!(list
        .markdown
        .contains(&r("| c-000001 | desc | L1-C1 → L1-C6 | open |")));
}
