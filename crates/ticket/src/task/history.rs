//! The history timeline's read model (TCK-0119, SPEC §7): every live ticket
//! matching the list filters, with its status history (TCK-0118), in one
//! pass — the `GET /api/history` core. No CLI surface: the frozen CLI tree
//! is untouched, and the markdown channel is a one-line count.
//!
//! Status scope differs from `list` on purpose: with no `status` words the
//! scope is EVERY status (a timeline of open work alone would hide the
//! closes it exists to show); explicit words resolve exactly like `list`'s
//! (group words, AND across repeats). Tombstones are always excluded.
//!
//! A legacy ticket (nothing recorded — its moves predate TCK-0118) answers
//! a one-entry history synthesized from what is known — its current status
//! since `status_changed_at` — with `recorded: false`, so the page can mark
//! the stretch before it as unknown rather than invent a status.

use serde_json::{json, Value};

use crate::discussion::Event;
use crate::envelope::Output;
use crate::error::TicketError;
use crate::model::TicketStatus;
use crate::project::resolution::ResolvedProject;
use crate::status_notes;
use crate::store::{DeletedFilter, ListedTicket, TicketFilter};

use super::{require, resolve_status_set, ListQuery};

/// The `GET /api/history` filters (the list surface minus the window).
#[derive(Debug, Clone, Default)]
pub struct HistoryQuery {
    /// Status words (`list` semantics); empty = every status.
    pub statuses: Vec<String>,
    /// Theme slugs (OR).
    pub themes: Vec<String>,
    /// Exact release.
    pub release: Option<u32>,
    /// Direct children of this parent only.
    pub parent: Option<String>,
}

/// Every matching live ticket with its history, `num` order.
pub fn history_with(
    resolved: &ResolvedProject,
    query: &HistoryQuery,
) -> Result<Output, TicketError> {
    if let Some(parent) = &query.parent {
        require(resolved, parent)?;
    }
    let status_set = resolve_status_set(&ListQuery {
        statuses: query.statuses.clone(),
        all: query.statuses.is_empty(),
        ..ListQuery::default()
    })?;
    let rows = match &status_set {
        // An explicit-but-empty intersection matches nothing.
        Some(set) if set.is_empty() => Vec::new(),
        _ => {
            let filter = TicketFilter {
                statuses: status_set.unwrap_or_default(),
                themes: query.themes.clone(),
                release: query.release.map(i64::from),
                parent: query.parent.clone(),
                deleted: DeletedFilter::Exclude,
                ..TicketFilter::default()
            };
            resolved.store.list_tickets_with_counts(&filter)?
        }
    };
    let notes = resolved.store.status_note_events()?;
    let not_ready = resolved.store.not_ready()?;
    let total = rows.len();
    Ok(Output::new(
        format!(
            "history: {total} ticket{}\n",
            if total == 1 { "" } else { "s" }
        ),
        json!({
            "rows": rows
                .iter()
                .map(|row| {
                    let notes = notes.get(&row.ticket.id).map_or(&[][..], Vec::as_slice);
                    let open = TicketStatus::parse(&row.ticket.status)
                        .is_some_and(|status| !status.is_closed());
                    let ready = open && !not_ready.contains_key(&row.ticket.id);
                    history_row_json(row, notes, ready)
                })
                .collect::<Vec<_>>(),
            "total": total,
            "shown": total,
            "truncated": false,
            "limit": 0,
        }),
    ))
}

/// One timeline row: identity, the filterable fields, and the history —
/// never the documents (the page draws bars, not bodies).
fn history_row_json(row: &ListedTicket, notes: &[Event], ready: bool) -> Value {
    let ticket = &row.ticket;
    let recorded = !ticket.status_history.is_empty();
    let history = status_notes::entries(ticket);
    let notes = status_notes::join(notes, &history);
    let row = json!({
        "id": ticket.id,
        "num": ticket.num,
        "title": ticket.title,
        "status": ticket.status,
        "theme": ticket.theme,
        "release": ticket.release,
        "parent": row.parent,
        "created_at": ticket.created_at,
        "closed_at": ticket.closed_at,
        "status_changed_at": ticket.status_changed_at,
        "history": history,
        "recorded": recorded,
        // TCK-p3gf: can it start now (§4.4 *Readiness*).
        "ready": ready,
    });
    super::with_status_notes(row, &notes)
}
