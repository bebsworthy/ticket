//! Board order on the CLI (TCK-0122): `ticket order <status> [get|set]`
//! and `ticket next`.
//!
//! TCK-0080 gave every open column a per-ticket order (`card_rank`) but
//! kept it board-only (q-000020); agents reading `ticket list` then saw an
//! unordered queue. The user reversed that ruling on 2026-11-12: board
//! order is the priority order, and the CLI reads and writes it.
//!
//! `order <status> set` is declarative on purpose — an agent states the
//! order it wants in one call instead of a chain of relative moves whose
//! correctness depends on a fresh view of the column. The rule
//! ([`crate::store::Store::apply_board_order`]): the listed tickets go
//! first, in listed order, and every unlisted ticket of the column keeps
//! its relative order after them. TCK-0133: each re-keyed ticket's
//! `ticket.md` `rank:` line changes, so the apply re-keys as few as it can
//! (unlisted cards never move their keys).

use serde_json::json;

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::mirror;
use crate::model::TicketStatus;
use crate::project::resolution::{resolve, ResolvedProject};
use crate::server::events;

use super::{list_with, read_stdin, show_with, ListQuery};

/// Parse a status argument that must name an open column.
fn open_status(word: &str) -> Result<TicketStatus, TicketError> {
    let status = TicketStatus::parse(word).ok_or_else(|| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "invalid status {word:?}: must be one of the open statuses idea|backlog|todo|doing"
            ),
        )
    })?;
    if status.is_closed() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "{word:?} is a closed status — closed columns carry no order (most recently \
                 closed first); use one of idea|backlog|todo|doing"
            ),
        ));
    }
    Ok(status)
}

/// The whole column in board order, as `ticket list` renders it.
fn column_query(status: TicketStatus) -> ListQuery {
    ListQuery {
        statuses: vec![status.as_str().to_string()],
        limit: Some(0),
        board_order: true,
        ..ListQuery::default()
    }
}

/// `ticket order <status> [get]` (env wrapper).
pub fn cmd_order_get(status: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let status = open_status(status)?;
    let resolved = resolve(ctx)?;
    order_get_with(&resolved, status)
}

/// Print one column top to bottom (the `ticket list --status S --limit 0`
/// render).
pub fn order_get_with(
    resolved: &ResolvedProject,
    status: TicketStatus,
) -> Result<Output, TicketError> {
    list_with(resolved, &column_query(status))
}

/// `ticket order <status> set` (env wrapper): IDs on stdin.
pub fn cmd_order_set(status: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let status = open_status(status)?;
    let input = read_stdin()?;
    let mut resolved = resolve(ctx)?;
    order_set_with(&mut resolved, status, &input)
}

/// Parse the stdin listing: one ticket per non-blank line, the ID being
/// the line's first token after an optional `-`/`*` bullet or `N.`
/// numbering; anything after the ID is ignored (so `- TCK-0001 · title`
/// works). IDs are matched case-insensitively ([`crate::ids::canonical`]:
/// upper-case prefix, lower-case suffix). A line whose first token is
/// not ID-shaped is an error — a silently dropped line would reorder the
/// column differently from what the caller wrote.
pub fn parse_order_input(input: &str) -> Result<Vec<String>, TicketError> {
    let mut ids: Vec<String> = Vec::new();
    for (index, line) in input.lines().enumerate() {
        let mut tokens = line.split_whitespace().peekable();
        let Some(first) = tokens.peek().copied() else {
            continue; // blank line
        };
        let is_bullet = first == "-"
            || first == "*"
            || (first.ends_with('.')
                && first.len() > 1
                && first[..first.len() - 1].bytes().all(|b| b.is_ascii_digit()));
        if is_bullet {
            tokens.next();
        }
        let token = tokens
            .next()
            .map(|token| token.trim_end_matches([',', ';']))
            .unwrap_or_default();
        if !looks_like_id(token) {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "line {}: expected a ticket ID (e.g. PRJ-k3v9), found {:?} — give one ID \
                     per line, top of the column first",
                    index + 1,
                    line.trim()
                ),
            ));
        }
        let id = crate::ids::canonical(token);
        if ids.contains(&id) {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                format!("{id} is listed twice — each ticket may appear once"),
            ));
        }
        ids.push(id);
    }
    if ids.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "no ticket IDs on stdin — give the column's IDs one per line, top first \
             (`ticket order <status>` prints the current order)",
        ));
    }
    Ok(ids)
}

/// Either id shape (TCK-0128), any case: `PREFIX-<hash>` or
/// `PREFIX-<digits>` once canonicalized.
fn looks_like_id(token: &str) -> bool {
    crate::ids::looks_like_id(&crate::ids::canonical(token))
}

/// Reorder one column: validate every listed id (exists, live, in this
/// column), apply in one transaction, regenerate the re-keyed tickets'
/// mirrors (TCK-0133: their `ticket.md` `rank:` lines), and print the new
/// column under a summary line.
pub fn order_set_with(
    resolved: &mut ResolvedProject,
    status: TicketStatus,
    input: &str,
) -> Result<Output, TicketError> {
    let ids = parse_order_input(input)?;
    // TCK-0128: legacy ids resolve through their aliases.
    let ids = ids
        .iter()
        .map(|id| resolved.store.resolve_ticket_id(id))
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen = std::collections::HashSet::new();
    if let Some(dup) = ids.iter().find(|id| !seen.insert(id.as_str())) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!("{dup} is listed twice — each ticket may appear once"),
        ));
    }
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // The TCK-0017 import-first rule: a hand-edited (or pulled) `rank:`
    // line of a listed ticket imports before the column is judged.
    let mut report = mirror::RegenReport::default();
    for id in &ids {
        report.merge(&mirror::import_pass(resolved, id)?);
    }
    for id in &ids {
        let ticket = resolved
            .store
            .get_ticket(id)?
            .filter(|ticket| ticket.deleted_at.is_none())
            .ok_or_else(|| {
                TicketError::new(
                    ErrorKind::NotFound,
                    format!(
                        "ticket {id} not found in project {} — check the id, or run `ticket \
                         order {}`",
                        resolved.shortcode,
                        status.as_str()
                    ),
                )
            })?;
        if ticket.status != status.as_str() {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "{id} is in {:?}, not {:?} — `order` reorders one column; move it first \
                     (`ticket task {id} move {}`)",
                    ticket.status,
                    status.as_str(),
                    status.as_str()
                ),
            ));
        }
    }
    let column_ids = |resolved: &ResolvedProject| -> Result<Vec<String>, TicketError> {
        Ok(resolved
            .store
            .board_sections()?
            .into_iter()
            .find(|(name, _)| name == status.as_str())
            .map(|(_, ids)| ids)
            .unwrap_or_default())
    };
    let before = column_ids(resolved)?;
    // `changed` = every re-keyed row (rarely a fallback re-space includes
    // tickets whose position did not move): their `rank:` lines and
    // `modified_at` moved, so their mirrors regenerate. `moved` = the
    // tickets whose position actually changed — what the caller sees.
    let changed = resolved
        .store
        .apply_board_order(&[(status.as_str().to_string(), ids)])?;
    let after = column_ids(resolved)?;
    let moved: Vec<String> = after
        .iter()
        .enumerate()
        .filter(|(index, id)| before.get(*index) != Some(*id))
        .map(|(_, id)| id.clone())
        .collect();
    for id in &changed {
        if let Some(ticket) = resolved.store.get_ticket(id)? {
            events::emit(resolved, events::Change::task("updated", &ticket));
        }
        report.merge(&mirror::regenerate_ticket(resolved, id)?);
    }
    let column = order_get_with(resolved, status)?;
    let summary = format!("order · {} · {} moved", status.as_str(), moved.len());
    let mut data = column.data;
    if let serde_json::Value::Object(map) = &mut data {
        map.insert("status".into(), json!(status.as_str()));
        map.insert("moved".into(), json!(moved));
    }
    Ok(
        Output::new(format!("{summary}\n\n{}", column.markdown), data)
            .with_warnings(super::drift_warnings(std::slice::from_ref(&report)))
            .with_notes(super::import_notes(&[report])),
    )
}

/// `ticket next` (env wrapper).
pub fn cmd_next(
    status: &str,
    stream: Option<&str>,
    brief: bool,
    claim: bool,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    if let Some(stream) = stream {
        // TCK-0138: the current ticket of a plan stream.
        let mut resolved = resolve(ctx)?;
        return crate::plan::next_stream_with(&mut resolved, stream, brief, claim);
    }
    let status = open_status(status)?;
    let mut resolved = resolve(ctx)?;
    if claim {
        next_claim_with(&mut resolved, status, brief)
    } else {
        next_with(&mut resolved, status, brief)
    }
}

/// The first ticket of `status`'s column that no Open ticket blocks
/// (`open_blockers == 0`, the board badge's rule — a done, canceled or
/// deleted blocker no longer blocks) and nobody holds (TCK-0137: an
/// assigned ticket is skipped with `skipped <ID>: assigned to <name>`).
/// Prints its show view (or, with `brief`, its agent briefing); the
/// tickets it skipped ride the notes channel. Nothing eligible is an
/// ordinary answer, not an error: exit 0, one explanatory line,
/// `data.id: null`.
pub fn next_with(
    resolved: &mut ResolvedProject,
    status: TicketStatus,
    brief: bool,
) -> Result<Output, TicketError> {
    let column = scan(resolved, status)?;
    let mut seen = Seen::default();
    for entry in &column.entries {
        let id = match entry {
            Entry::Skip { note, json } => {
                seen.skip(note, json.clone());
                continue;
            }
            Entry::Eligible(id) => id.clone(),
        };
        let out = view(resolved, &id, brief)?;
        let clarify = Clarify::scan(resolved)?;
        let data = json!({
            "id": id,
            "status": status.as_str(),
            "skipped": seen.skipped,
            "view": out.data,
        });
        let mut next = Output::new(out.markdown, data).with_notes(seen.notes);
        next.raw = out.raw;
        return Ok(clarify.attach(next));
    }
    let clarify = Clarify::scan(resolved)?;
    Ok(clarify.attach(column.nothing(status, seen)))
}

/// `ticket next --claim` (TCK-0137): [`next_with`]'s pick, claimed for the
/// current actor (`task <ID> claim`). A lost race moves on to the next
/// eligible ticket in `next` order; only when every one is lost does it
/// fail (exit 1, a Conflict). Nothing eligible at all stays the ordinary
/// exit-0 `data.id: null` answer. The output is the claimed ticket's view
/// (or briefing) with `data.claimed: true` and the claim's `changed`.
pub fn next_claim_with(
    resolved: &mut ResolvedProject,
    status: TicketStatus,
    brief: bool,
) -> Result<Output, TicketError> {
    let actor = crate::actor::require(resolved)?;
    let column = scan(resolved, status)?;
    let mut seen = Seen::default();
    let mut lost = 0usize;
    for entry in &column.entries {
        let id = match entry {
            Entry::Skip { note, json } => {
                seen.skip(note, json.clone());
                continue;
            }
            Entry::Eligible(id) => id.clone(),
        };
        let claimed = match super::claim_as(resolved, &id, &actor) {
            Ok(out) => out,
            Err(err) if crate::store::is_lost_claim(&err) => {
                let holder = err
                    .details
                    .get("assignee")
                    .and_then(|value| value.as_str())
                    .map(str::to_string);
                let note = match &holder {
                    Some(holder) => format!("skipped {id}: claimed by {holder} meanwhile"),
                    None => format!("skipped {id}: changed meanwhile"),
                };
                seen.skip(&note, json!({ "id": id, "assignee": holder }));
                lost += 1;
                continue;
            }
            Err(err) => return Err(err),
        };
        let out = view(resolved, &id, brief)?;
        let data = json!({
            "id": id,
            "status": status.as_str(),
            "skipped": seen.skipped,
            "claimed": true,
            "changed": claimed.data.get("changed").cloned().unwrap_or_else(|| json!([])),
            "view": out.data,
        });
        let mut notes = seen.notes;
        notes.extend(claimed.notes);
        let mut next = Output::new(out.markdown, data)
            .with_notes(notes)
            .with_warnings(claimed.warnings);
        next.raw = out.raw;
        return Ok(Clarify::scan(resolved)?.attach(next));
    }
    if lost == 0 {
        let clarify = Clarify::scan(resolved)?;
        return Ok(clarify.attach(column.nothing(status, seen)));
    }
    Err(TicketError::new(
        ErrorKind::Conflict,
        format!(
            "next --claim: every eligible ticket in the {} column was claimed by someone else \
             first ({lost} lost) — run it again",
            status.as_str()
        ),
    )
    .with_details(json!({ "status": status.as_str(), "skipped": seen.skipped })))
}

/// Most clarify requests `next` lists by name (TCK-6cbv); the rest are
/// counted in one `… and N more` line.
const CLARIFY_NOTE_CAP: usize = 5;

/// The project's standing clarify requests (TCK-6cbv): flagged open
/// questions block a human, so `next` (and `--claim`, `--stream`) names
/// them first — one notes-channel line each before the pick's own notes,
/// capped at [`CLARIFY_NOTE_CAP`], and `data.clarify: [{ticket, qid}]`
/// (every one; the key only when there is one).
pub(crate) struct Clarify {
    requests: Vec<(String, String)>,
}

impl Clarify {
    pub(crate) fn scan(resolved: &ResolvedProject) -> Result<Clarify, TicketError> {
        Ok(Clarify {
            requests: resolved.store.clarify_requests()?,
        })
    }

    /// `out` with the clarify lines prepended to its notes and
    /// `data.clarify` set — unchanged when nothing is flagged.
    pub(crate) fn attach(self, mut out: Output) -> Output {
        if self.requests.is_empty() {
            return out;
        }
        let mut notes: Vec<String> = self
            .requests
            .iter()
            .take(CLARIFY_NOTE_CAP)
            .map(|(ticket, qid)| {
                format!("clarify requested: {ticket} {qid} — edit it (question edit)")
            })
            .collect();
        if self.requests.len() > CLARIFY_NOTE_CAP {
            notes.push(format!(
                "… and {} more (see the Questions inbox in `ticket serve`)",
                self.requests.len() - CLARIFY_NOTE_CAP
            ));
        }
        notes.append(&mut out.notes);
        out.notes = notes;
        if let serde_json::Value::Object(map) = &mut out.data {
            map.insert(
                "clarify".into(),
                self.requests
                    .iter()
                    .map(|(ticket, qid)| json!({ "ticket": ticket, "qid": qid }))
                    .collect(),
            );
        }
        out
    }
}

/// The pick's render: the show view or the agent briefing.
fn view(resolved: &mut ResolvedProject, id: &str, brief: bool) -> Result<Output, TicketError> {
    if brief {
        crate::brief::brief_with(resolved, id)
    } else {
        show_with(resolved, id)
    }
}

/// One scanned row of the column.
enum Entry {
    /// Blocked or (TCK-0137) assigned: the note and the `skipped` item.
    Skip {
        note: String,
        json: serde_json::Value,
    },
    Eligible(String),
}

/// One `next` scan of a column, in board order.
struct Column {
    rows: usize,
    any_assigned: bool,
    entries: Vec<Entry>,
}

/// The skips reported so far (only those before the pick are reported).
#[derive(Default)]
struct Seen {
    skipped: Vec<serde_json::Value>,
    notes: Vec<String>,
}

impl Seen {
    fn skip(&mut self, note: &str, json: serde_json::Value) {
        self.notes.push(note.to_string());
        self.skipped.push(json);
    }
}

impl Column {
    /// The exit-0 "nothing" answer (`data.id: null`).
    fn nothing(&self, status: TicketStatus, seen: Seen) -> Output {
        let line = if self.rows == 0 {
            format!("next: nothing — the {} column is empty", status.as_str())
        } else if self.any_assigned {
            format!(
                "next: nothing — every ticket in the {} column is blocked or assigned",
                status.as_str()
            )
        } else {
            format!(
                "next: nothing — every ticket in the {} column is blocked",
                status.as_str()
            )
        };
        Output::new(
            line,
            json!({ "id": null, "status": status.as_str(), "skipped": seen.skipped }),
        )
        .with_notes(seen.notes)
    }
}

/// Scan `status`'s column in board order (see [`next_with`] for the
/// skip rules). The blocker lookup runs only for blocked rows.
fn scan(resolved: &ResolvedProject, status: TicketStatus) -> Result<Column, TicketError> {
    let rows = resolved
        .store
        .list_tickets_with_counts(&crate::store::TicketFilter {
            statuses: vec![status.as_str().to_string()],
            order: crate::store::TicketOrder::Board,
            ..crate::store::TicketFilter::default()
        })?;
    let mut column = Column {
        rows: rows.len(),
        any_assigned: false,
        entries: Vec::with_capacity(rows.len()),
    };
    for row in &rows {
        if row.open_blockers > 0 {
            let mut blockers = Vec::new();
            for blocker in resolved.store.ticket_links(&row.ticket.id)?.blocked_by {
                let open = resolved.store.get_ticket(&blocker)?.is_some_and(|ticket| {
                    ticket.deleted_at.is_none()
                        && TicketStatus::parse(&ticket.status).is_some_and(|s| !s.is_closed())
                });
                if open {
                    blockers.push(blocker);
                }
            }
            column.entries.push(Entry::Skip {
                note: format!(
                    "skipped {}: blocked by {}",
                    row.ticket.id,
                    blockers.join(", ")
                ),
                json: json!({
                    "id": row.ticket.id,
                    "open_blockers": row.open_blockers,
                }),
            });
            continue;
        }
        if let Some(holder) = &row.ticket.assignee {
            column.any_assigned = true;
            column.entries.push(Entry::Skip {
                note: format!("skipped {}: assigned to {holder}", row.ticket.id),
                json: json!({ "id": row.ticket.id, "assignee": holder }),
            });
            continue;
        }
        column.entries.push(Entry::Eligible(row.ticket.id.clone()));
    }
    Ok(column)
}
