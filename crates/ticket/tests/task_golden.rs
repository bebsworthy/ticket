//! Provisional golden tests for the TCK-0004 renders (`ticket-show`,
//! `changed:` lines, tombstone). TCK-0009 formalizes the markdown contract
//! and re-pins these against `MD_FMT_VERSION`; until then these files pin
//! the provisional shapes byte-for-byte so they cannot churn silently
//! between now and then (CONVENTIONS: goldens under tests/golden/).

use ticket::model::Ticket;
use ticket::render;
use ticket::store::{TicketCounts, TicketLinks};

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

/// Load one golden file (fails with the path on any I/O problem).
fn golden(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read golden {name} ({}): {err}", path.display()))
}

#[test]
fn ticket_show_render_is_pinned_by_the_golden_file() {
    let ticket = base_ticket();
    let links = TicketLinks {
        blocks: vec!["PRJ-0031".to_string()],
        blocked_by: vec!["PRJ-0050".to_string()],
        related: vec!["PRJ-0007".to_string()],
    };
    let counts = TicketCounts {
        open_comments: 1,
        open_questions: 2,
    };
    let rendered = render::ticket_show(&ticket, &links, &counts);
    assert_eq!(
        format!("{rendered}\n"),
        golden("ticket-show.md"),
        "ticket-show render drifted from the golden file — if the change is \
         intentional, update tests/golden/ticket-show.md in the same commit"
    );
    // Deterministic across calls (nothing time- or map-order-dependent).
    assert_eq!(rendered, render::ticket_show(&ticket, &links, &counts));
}

#[test]
fn changed_lines_are_pinned_by_the_golden_file() {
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
        format!("{}\n", render::changed_markdown(&entries)),
        golden("changed-lines.txt"),
        "changed: lines drifted from the golden file — if the change is \
         intentional, update tests/golden/changed-lines.txt in the same commit"
    );
    // Identical tickets produce no entries.
    assert!(render::changed_entries(&old, &old).is_empty());
    // The JSON payload form drops the markdown prefix.
    assert_eq!(
        entries[0],
        "title: Implement the smurf -> Implement the smurf in the zorglub"
    );
}

#[test]
fn tombstone_render_is_pinned_by_the_golden_file() {
    let mut ticket = base_ticket();
    ticket.deleted_at = Some("2026-08-24T14:00:00Z".to_string());
    assert_eq!(
        format!("{}\n", render::tombstone(&ticket)),
        golden("tombstone.md"),
        "tombstone render drifted from the golden file — if the change is \
         intentional, update tests/golden/tombstone.md in the same commit"
    );
}
