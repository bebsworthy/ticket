//! Markdown output contract (stable sections, always-visible ID — SPEC §6).
//! Formalized (and golden-pinned as a contract) in TCK-0009.
//!
//! TCK-0004 ships the **provisional** renders its commands need — the full
//! ticket view, the `changed:` mutation lines, and the delete tombstone —
//! simple and deterministic, pinned by provisional golden files under
//! `crates/ticket/tests/golden/` (renamed/re-pinned when TCK-0009 defines
//! the versioned contract; `MD_FMT_VERSION` stays 0 until then).

use crate::model::{Ticket, TicketStatus};
use crate::store::{ContentTarget, LinkEntries, TicketCounts, TicketLinks};

/// How many characters of a target's title the `links` view shows inline
/// before truncating to `…` (TCK-0007 spec shows an ellipsis; the width is
/// this ticket's pick — deterministic, char-boundary safe).
const LINKS_TITLE_WIDTH: usize = 40;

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

/// The one-line content-write summary (TCK-0006 spec, format frozen):
///
/// ```text
/// spec: 12 → 31 lines · hash 4f2a→9c11 · rev 77bd0231→e0f5aa42
/// ```
///
/// Line counts are of the old/new canonical documents (their `\n` count —
/// canonical docs end in exactly one); the document hash prefixes are the
/// first 4 hex chars, the revision prefixes the first 8. Note the asymmetry:
/// the line counts use a spaced unicode `→`, the hash/rev pairs an unspaced
/// one — both deliberate parts of the frozen format (TCK-0004's `changed:`
/// lines keep their ASCII `->`; different outputs, both frozen). Content
/// commands print this line ONLY (no full ticket render) — the TCK-0006
/// spec's carve-out from the "mutations print the updated entity" rule.
pub fn content_summary(target: ContentTarget, old: &Ticket, new: &Ticket) -> String {
    let (old_doc, new_doc, old_hash, new_hash) = match target {
        ContentTarget::Desc => (
            old.description.as_str(),
            new.description.as_str(),
            old.desc_hash.as_str(),
            new.desc_hash.as_str(),
        ),
        ContentTarget::Spec => (
            old.spec.as_str(),
            new.spec.as_str(),
            old.spec_hash.as_str(),
            new.spec_hash.as_str(),
        ),
    };
    format!(
        "{}: {} → {} lines · hash {}→{} · rev {}→{}",
        target.as_str(),
        canonical_line_count(old_doc),
        canonical_line_count(new_doc),
        prefix(old_hash, 4),
        prefix(new_hash, 4),
        prefix(&old.revision, 8),
        prefix(&new.revision, 8),
    )
}

/// Line count of a canonical document: its `\n` characters (a canonical
/// doc is either empty — 0 lines — or ends in exactly one `\n`). Shared by
/// the summary line and the JSON payload of content writes.
pub fn canonical_line_count(doc: &str) -> usize {
    doc.bytes().filter(|byte| *byte == b'\n').count()
}

/// First `n` chars of a hash prefix (hashes are 16-char ASCII hex; the
/// bounded take only guards synthetic/test values).
fn prefix(hash: &str, n: usize) -> &str {
    &hash[..hash.len().min(n)]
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

/// The `task <ID> links` view (TCK-0007 spec, shape spec-exact):
///
/// ```text
/// # TCK-0010 · links
///
/// blocks:      TCK-0011 (Drift detection…), TCK-0017 (Mirror auto-import)
/// blocked-by:  TCK-0005 (Document hashes…)
/// related:     TCK-0017 (Mirror auto-import)
/// ```
///
/// Titles sit inline (agents don't re-fetch); labels align at column 14.
/// Empty lists render `-` (the show line's convention). Titles longer than
/// [`LINKS_TITLE_WIDTH`] chars are cut at a char boundary, right-trimmed,
/// and end in `…`. Provisional like every render here — TCK-0009 re-pins.
pub fn links_view(id: &str, entries: &LinkEntries) -> String {
    let line = |label: &str, list: &[crate::store::LinkEntry]| {
        let label = format!("{label:<12} ");
        if list.is_empty() {
            return format!("{label}-");
        }
        let items = list
            .iter()
            .map(|entry| format!("{} ({})", entry.id, links_title(&entry.title)))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{label}{items}")
    };
    format!(
        "# {id} · links\n\n{}\n{}\n{}",
        line("blocks:", &entries.blocks),
        line("blocked-by:", &entries.blocked_by),
        line("related:", &entries.related),
    )
}

/// One inline title for the `links` view, truncated at
/// [`LINKS_TITLE_WIDTH`] chars (char boundary, trailing whitespace trimmed
/// before the ellipsis — titles are single-line by validation, so no other
/// normalization is needed).
fn links_title(title: &str) -> String {
    if title.chars().count() <= LINKS_TITLE_WIDTH {
        return title.to_string();
    }
    let cut: String = title.chars().take(LINKS_TITLE_WIDTH).collect();
    format!("{}…", cut.trim_end())
}
