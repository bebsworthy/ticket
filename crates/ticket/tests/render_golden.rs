//! The TCK-0009 golden regime: every contractual render is generated from
//! the deterministic fixture project (`tests/common/`) and byte-compared
//! against `tests/golden/`. Re-pin deliberately:
//!
//! ```text
//! BLESS=1 cargo test --test render_golden
//! ```
//!
//! then commit the golden files **together with the `MD_FMT_VERSION` bump**
//! — `scripts/check-goldens.sh` (CI + `just check-goldens`) fails a diff
//! that touches goldens without the version change.
//!
//! Two goldens stay deliberately synthetic (still byte-stable): the
//! `changed:` lines and the content-summary line embed the write-time
//! timestamps the store computes from the clock, which a fixture cannot
//! fix without inventing a clock-injection seam; fixed-string pairs pin
//! MORE than a fixture pair could (the closed/deleted entries), and the
//! content summary reproduces the TCK-0006 spec's own example bytes. The
//! content-summary golden lives in `content_commands.rs` beside its spec.

mod common;

use std::path::PathBuf;

use common::Fixture;
use ticket::model::Ticket;
use ticket::render;
use ticket::task::{list_with, show_with, ListQuery};

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(name)
}

/// Byte-compare `rendered` (one trailing newline added) against the golden
/// file — or rewrite the file when `BLESS` is set (re-pinning mode).
fn check_or_bless(name: &str, rendered: &str) {
    let path = golden_path(name);
    if std::env::var_os("BLESS").is_some() {
        std::fs::write(&path, format!("{rendered}\n"))
            .unwrap_or_else(|err| panic!("cannot write golden {name} ({}): {err}", path.display()));
        return;
    }
    let pinned = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read golden {name} ({}): {err}", path.display()));
    assert_eq!(
        format!("{rendered}\n"),
        pinned,
        "{name} drifted from the golden file — if the change is intentional, \
         re-pin with `BLESS=1 cargo test --test render_golden` and bump \
         render::MD_FMT_VERSION in the same change"
    );
}

fn query() -> ListQuery {
    ListQuery::default()
}

// --- show -----------------------------------------------------------------------

#[test]
fn show_with_empty_relations_is_pinned() {
    let mut resolved = Fixture::new().resolved();
    let out = show_with(&mut resolved, "TCK-0005").expect("show");
    // Contract spot-checks the golden also pins: no relation lines at all
    // (omitted entirely — not `related: -`), no question ids at count 0.
    assert!(!out.markdown.contains("related:"));
    assert!(!out.markdown.contains("blocks:"));
    assert!(out
        .markdown
        .contains("open questions: 0 · open comments: 0"));
    check_or_bless("show-empty.md", &out.markdown);
}

#[test]
fn show_with_full_relations_is_pinned() {
    let mut resolved = Fixture::new().resolved();
    let out = show_with(&mut resolved, "TCK-0006").expect("show");
    assert!(out
        .markdown
        .contains("open questions: 2 (q-000001, q-000002) · open comments: 1"));
    check_or_bless("show-full.md", &out.markdown);
}

#[test]
fn show_of_a_deleted_ticket_carries_the_banner() {
    let mut resolved = Fixture::new().resolved();
    let out = show_with(&mut resolved, "TCK-0007").expect("show");
    assert!(out
        .markdown
        .starts_with("**[DELETED]** 2026-08-23 — soft-deleted;"));
    check_or_bless("show-deleted.md", &out.markdown);
}

// --- list -----------------------------------------------------------------------

#[test]
fn list_default_scope_is_pinned() {
    let resolved = Fixture::new().resolved();
    let out = list_with(&resolved, &query()).expect("list");
    assert!(out
        .markdown
        .starts_with("| ID | Status | Title | Theme | Rel |\n|---|---|---|---|---|\n| TCK-0001 |"));
    // 5 matches, under the default limit: no hint line.
    assert!(!out.markdown.contains("…("));
    check_or_bless("list-default.md", &out.markdown);
}

#[test]
fn list_truncation_hint_is_pinned() {
    let resolved = Fixture::new().resolved();
    let out = list_with(
        &resolved,
        &ListQuery {
            limit: Some(2),
            ..query()
        },
    )
    .expect("list");
    assert!(out
        .markdown
        .ends_with("…(2 of 5 — use --limit/--status to narrow)"));
    check_or_bless("list-truncated.md", &out.markdown);
}

#[test]
fn list_status_filter_is_pinned() {
    let resolved = Fixture::new().resolved();
    let out = list_with(
        &resolved,
        &ListQuery {
            statuses: vec!["doing".to_string()],
            ..query()
        },
    )
    .expect("list");
    check_or_bless("list-filters.md", &out.markdown);
}

// --- links view + tombstone (fixture re-pins of TCK-0004/0007 goldens) -----------

#[test]
fn links_view_is_pinned_from_the_fixture() {
    let mut resolved = Fixture::new().resolved();
    let out = ticket::task::links_with(&mut resolved, "TCK-0006").expect("links");
    check_or_bless("links-view.md", &out.markdown);
}

#[test]
fn tombstone_is_pinned_from_the_fixture() {
    let resolved = Fixture::new().resolved();
    let ticket = resolved
        .store
        .get_ticket("TCK-0007")
        .expect("read")
        .expect("row");
    check_or_bless("tombstone.md", &render::tombstone(&ticket));
}

// --- changed lines (synthetic pair; see module docs) -----------------------------

#[test]
fn changed_lines_are_pinned() {
    fn base_ticket() -> Ticket {
        Ticket {
            id: "TCK-0042".to_string(),
            num: 42,
            title: "Implement the smurf in the zorglub".to_string(),
            status: "doing".to_string(),
            theme: Some("user-experience".to_string()),
            release: Some(2),
            created_at: "2026-08-24T10:00:00Z".to_string(),
            modified_at: "2026-08-24T12:30:00Z".to_string(),
            closed_at: None,
            desc_hash: "d1".to_string(),
            spec_hash: "s1".to_string(),
            revision: "r9".to_string(),
            description: "The zorglub needs a smurf because…".to_string(),
            spec: "## Plan".to_string(),
            deleted_at: None,
        }
    }
    let mut old = base_ticket();
    old.title = "Implement the smurf".to_string();
    old.status = "todo".to_string();
    old.theme = None;
    old.release = None;
    old.description = String::new();
    let mut new = base_ticket();
    new.status = "done".to_string();
    new.theme = Some("storage".to_string());
    new.closed_at = Some("2026-08-24T13:00:00Z".to_string());
    new.description = "Now with a description.".to_string();

    let entries = render::changed_entries(&old, &new);
    assert_eq!(
        entries[0],
        "title: Implement the smurf -> Implement the smurf in the zorglub"
    );
    assert!(render::changed_entries(&old, &old).is_empty());
    check_or_bless("changed-lines.txt", &render::changed_markdown(&entries));
}

// --- determinism (spec Tests: two connections, identical bytes) ------------------

#[test]
fn rendering_twice_from_two_connections_is_byte_identical() {
    let fixture = Fixture::new();
    let mut first = fixture.resolved();
    let mut second = fixture.resolved();
    let show_a = show_with(&mut first, "TCK-0006").expect("show a");
    let show_b = show_with(&mut second, "TCK-0006").expect("show b");
    assert_eq!(show_a.markdown, show_b.markdown);
    assert_eq!(show_a.data.to_string(), show_b.data.to_string());
    let list_a = list_with(&first, &query()).expect("list a");
    let list_b = list_with(&second, &query()).expect("list b");
    assert_eq!(list_a.markdown, list_b.markdown);
    assert_eq!(list_a.data.to_string(), list_b.data.to_string());
    // And against a fresh fixture build in the same process.
    let mut third = Fixture::new().resolved();
    let show_c = show_with(&mut third, "TCK-0006").expect("show c");
    assert_eq!(show_a.markdown, show_c.markdown);
}

// --- inline truncation (contract rule, unit level) -------------------------------

#[test]
fn show_relation_titles_truncate_at_40_chars() {
    let long_title = "x".repeat(61);
    let entries = ticket::store::LinkEntries {
        blocks: vec![ticket::store::LinkEntry {
            id: "TCK-0001".to_string(),
            title: long_title.clone(),
        }],
        blocked_by: vec![],
        related: vec![],
    };
    let ticket = Ticket {
        id: "TCK-0002".to_string(),
        num: 2,
        title: "T".to_string(),
        status: "todo".to_string(),
        theme: None,
        release: None,
        created_at: "2026-08-24T10:00:00Z".to_string(),
        modified_at: "2026-08-24T10:00:00Z".to_string(),
        closed_at: None,
        desc_hash: "d".to_string(),
        spec_hash: "s".to_string(),
        revision: "r".to_string(),
        description: String::new(),
        spec: String::new(),
        deleted_at: None,
    };
    let counts = Default::default();
    let rendered = render::ticket_show(&ticket, &entries, &counts);
    assert!(
        rendered.contains(&format!("blocks: TCK-0001 ({}…)", "x".repeat(40))),
        "{rendered}"
    );
    // Spec summary of an empty spec: 0 lines + the empty-document hash.
    assert!(
        rendered.contains("## Spec summary\n\n0 lines · hash "),
        "{rendered}"
    );
}
