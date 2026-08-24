//! Markdown output contract (stable sections, always-visible ID — SPEC §6).
//! Formalized (and golden-pinned as a contract) in TCK-0009.
//!
//! TCK-0004 ships the **provisional** renders its commands need — the full
//! ticket view, the `changed:` mutation lines, and the delete tombstone —
//! simple and deterministic, pinned by provisional golden files under
//! `crates/ticket/tests/golden/` (renamed/re-pinned when TCK-0009 defines
//! the versioned contract; `MD_FMT_VERSION` stays 0 until then).

use crate::model::{Ticket, TicketStatus};
use crate::store::{TicketCounts, TicketLinks};

/// Render one ticket for `task new`/`update`/`move`/`edit`/`restore`/`show`
/// markdown output: heading with ID + title + status, one metadata line,
/// links line, open-item counts, then the description (SPEC §6 sketch).
pub fn ticket_show(ticket: &Ticket, links: &TicketLinks, counts: &TicketCounts) -> String {
    let status = status_tag(&ticket.status);
    let theme = ticket.theme.as_deref().unwrap_or("-");
    let release = match ticket.release {
        Some(release) => release.to_string(),
        None => "-".to_string(),
    };
    let closed = match &ticket.closed_at {
        Some(at) => format!(" · closed {at}"),
        None => String::new(),
    };
    let deleted = match &ticket.deleted_at {
        Some(at) => format!(" · deleted {at}"),
        None => String::new(),
    };
    let mut meta = format!(
        "theme: {theme} · release: {release} · created {} · modified {}{closed}{deleted}",
        ticket.created_at, ticket.modified_at
    );
    // Links line: `blocks`/`related` from the SPEC §6 sketch, plus the
    // derived `blocked by` when present; `-` for an empty list.
    let joined = |list: &[String]| {
        if list.is_empty() {
            "-".to_string()
        } else {
            list.join(", ")
        }
    };
    meta.push_str(&format!(
        "\nblocks: {} · blocked by: {} · related: {}",
        joined(&links.blocks),
        joined(&links.blocked_by),
        joined(&links.related)
    ));
    meta.push_str(&format!(
        "\nopen questions: {} · open comments: {}",
        counts.open_questions, counts.open_comments
    ));
    let description = if ticket.description.is_empty() {
        "(no description)"
    } else {
        ticket.description.as_str()
    };
    format!(
        "# {} · {}   [{}]\n\n{meta}\n\n## Description\n\n{description}",
        ticket.id, ticket.title, status
    )
}

/// The bare `field: old -> new` entry per mutated field (TCK-0004 spec:
/// agents verify without re-reading). Field order is fixed: title, status,
/// theme, release, closed, deleted, description (metadata first, content
/// last). `None` renders as `(none)`; description renders as char counts.
pub fn changed_entries(old: &Ticket, new: &Ticket) -> Vec<String> {
    fn optional(value: &Option<String>) -> &str {
        value.as_deref().unwrap_or("(none)")
    }
    let mut entries = Vec::new();
    if old.title != new.title {
        entries.push(format!("title: {} -> {}", old.title, new.title));
    }
    if old.status != new.status {
        entries.push(format!("status: {} -> {}", old.status, new.status));
    }
    if old.theme != new.theme {
        entries.push(format!(
            "theme: {} -> {}",
            optional(&old.theme),
            optional(&new.theme)
        ));
    }
    if old.release != new.release {
        let release = |value: Option<i64>| match value {
            Some(release) => release.to_string(),
            None => "(none)".to_string(),
        };
        entries.push(format!(
            "release: {} -> {}",
            release(old.release),
            release(new.release)
        ));
    }
    if old.closed_at != new.closed_at {
        entries.push(format!(
            "closed: {} -> {}",
            optional(&old.closed_at),
            optional(&new.closed_at)
        ));
    }
    if old.deleted_at != new.deleted_at {
        entries.push(format!(
            "deleted: {} -> {}",
            optional(&old.deleted_at),
            optional(&new.deleted_at)
        ));
    }
    if old.description != new.description {
        entries.push(format!(
            "description: {} -> {} chars",
            old.description.chars().count(),
            new.description.chars().count()
        ));
    }
    entries
}

/// The markdown form of [`changed_entries`]: one `changed: field: old -> new`
/// line per entry (empty string when nothing changed).
pub fn changed_markdown(entries: &[String]) -> String {
    entries
        .iter()
        .map(|entry| format!("changed: {entry}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The soft-delete tombstone summary: id, title, dates (TCK-0004 spec).
pub fn tombstone(ticket: &Ticket) -> String {
    format!(
        "deleted {} · {}\ncreated: {} · modified: {} · deleted: {}",
        ticket.id,
        ticket.title,
        ticket.created_at,
        ticket.modified_at,
        ticket.deleted_at.as_deref().unwrap_or("(none)")
    )
}

/// The DELETED banner shown above a deleted ticket's render (`show` works
/// on tombstones, with the banner).
pub fn deleted_banner(ticket: &Ticket) -> String {
    format!(
        "**[DELETED]** {} — soft-deleted; `ticket task {} restore` recovers it",
        ticket.deleted_at.as_deref().unwrap_or_default(),
        ticket.id
    )
}

/// `[DOING]`-style status tag helper (uppercase, hyphens become spaces).
pub fn status_tag(status: &str) -> String {
    TicketStatus::parse(status)
        .map(|s| s.as_str().to_uppercase().replace('-', " "))
        .unwrap_or_else(|| status.to_uppercase())
}
