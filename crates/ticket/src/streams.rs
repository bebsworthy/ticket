//! Work streams (TCK-0138, SPEC §4.7): `ticket stream …` and
//! `ticket next --stream <S>`.
//!
//! One set of streams per project, disposable and reworkable, modelled on
//! CI jobs with `needs:`. A **stream** is a name, an ordered list of
//! tickets (the work sequence) and a set of `after` streams. Streams with
//! no `after` path between them run in parallel.
//!
//! Streams are advisory sequencing, never a fact about the tickets: they
//! live in the database only (no mirror, not in git — other clones do not
//! see them, worktrees share them through the TCK-0104 redirect), never
//! move a ticket, never reject a move, and never create, remove or read
//! as a `blocks` link, a rank or a board position. Every state below is
//! computed on read from the tickets' current status:
//!
//! - a ticket is **closed** for its stream when its status is `done` or
//!   `canceled`, or it is soft-deleted (so a stream can finish); a purged
//!   ticket's item is gone (the `plan_items` FK cascade);
//! - a stream is `done` when every ticket is closed; `active` when one of
//!   its tickets is in `doing` or the stream is claimed; `ready` when every
//!   stream it comes after — transitively — is done; `waiting` otherwise;
//! - the stream's **current ticket** is its first ticket that is not
//!   closed. `next --stream` answers it or nothing — it never skips ahead.
//!
//! Input and output share one markdown format (`## <name> [after <name>,
//! …]` headings, `- <ID>` items, anything after the ID ignored), so
//! `ticket stream` output round-trips through `ticket stream set` after edits:
//! the state lines are plain text the parser ignores, a level-1 heading
//! (`# Todo in no stream`) closes the last stream, and a soft-deleted item is
//! printed struck through (`~~ID~~`), which still parses.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read;

use serde_json::{json, Value};

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::model::{Ticket, TicketStatus};
use crate::project::resolution::{resolve, ResolvedProject};
use crate::read_id;
use crate::server::events;
use crate::store::{
    ClaimMode, ClaimRequest, NotReadyReasons, StreamRow, StreamSpec, TicketFilter, TicketOrder,
};

// --- parsing -------------------------------------------------------------------

/// One stream as written in the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedStream {
    pub name: String,
    pub after: Vec<String>,
    pub items: Vec<ParsedItem>,
    /// 1-based line of the heading.
    pub line: usize,
}

/// One `- <ID>` item: the id as written (canonical case), its line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedItem {
    pub id: String,
    pub line: usize,
}

/// `[A-Za-z0-9_-]+`.
pub fn valid_stream_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn syntax_error(line: usize, message: String) -> TicketError {
    TicketError::new(ErrorKind::Invalid, format!("line {line}: {message}"))
        .with_details(json!({ "line": line }))
}

/// Parse the `stream set` input (SPEC §4.7): `## <name>` headings with an
/// optional ` after <name>[, <name>…]`, `- <ID>` items (a `*` bullet or
/// `N.` numbering also works; a `~~ID~~` strike-through parses as the ID;
/// anything after the ID is ignored). A level-1 heading closes the
/// current stream; blank lines, other text, and items outside a stream are
/// ignored. Syntax only — names, ids and ordering are judged by
/// [`stream_set_with`]'s validation.
pub fn parse_streams(input: &str) -> Result<Vec<ParsedStream>, TicketError> {
    let mut streams: Vec<ParsedStream> = Vec::new();
    let mut open = false;
    for (index, raw) in input.lines().enumerate() {
        let line_no = index + 1;
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("##") {
            if !rest.starts_with('#') {
                streams.push(parse_heading(rest, line_no)?);
                open = true;
                continue;
            }
        }
        if line == "#" || line.starts_with("# ") {
            // A level-1 heading (`# Todo in no stream`) ends the stream.
            open = false;
            continue;
        }
        let Some(id) = item_id(line) else {
            continue;
        };
        if !open {
            continue; // between sections: ignored
        }
        if !crate::ids::looks_like_id(&crate::ids::canonical(id)) {
            return Err(syntax_error(
                line_no,
                format!(
                    "expected a ticket ID after the bullet (e.g. `- PRJ-k3v9`), found {:?}",
                    line
                ),
            ));
        }
        if let Some(stream) = streams.last_mut() {
            stream.items.push(ParsedItem {
                id: crate::ids::canonical(id),
                line: line_no,
            });
        }
    }
    Ok(streams)
}

/// The text after `##` → name and `after` list.
fn parse_heading(rest: &str, line: usize) -> Result<ParsedStream, TicketError> {
    let expected = "expected `## <name>` or `## <name> after <name>[, <name>…]`";
    let spaced = rest.replace(',', " ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let Some(name) = tokens.first().copied() else {
        return Err(syntax_error(
            line,
            format!("{expected} — the heading has no name"),
        ));
    };
    if !valid_stream_name(name) {
        return Err(syntax_error(
            line,
            format!("invalid stream name {name:?} — use letters, digits, `_` and `-`"),
        ));
    }
    let mut after = Vec::new();
    if tokens.len() > 1 {
        if !tokens[1].eq_ignore_ascii_case("after") {
            return Err(syntax_error(
                line,
                format!("{expected}, found {:?}", format!("##{rest}").trim()),
            ));
        }
        if tokens.len() == 2 {
            return Err(syntax_error(
                line,
                format!("{expected} — `after` names no stream"),
            ));
        }
        for other in &tokens[2..] {
            if !valid_stream_name(other) {
                return Err(syntax_error(
                    line,
                    format!("invalid stream name {other:?} after `after`"),
                ));
            }
            if !after.iter().any(|seen: &String| seen == other) {
                after.push((*other).to_string());
            }
        }
    }
    Ok(ParsedStream {
        name: name.to_string(),
        after,
        items: Vec::new(),
        line,
    })
}

/// The first token after a list bullet (`-`, `*`, `N.`), if `line` is an
/// item line.
fn item_token(line: &str) -> Option<&str> {
    let mut tokens = line.split_whitespace();
    let first = tokens.next()?;
    let numbered = first.len() > 1
        && first.ends_with('.')
        && first[..first.len() - 1].bytes().all(|b| b.is_ascii_digit());
    if first == "-" || first == "*" || numbered {
        return Some(tokens.next().unwrap_or(""));
    }
    None
}

/// The ID of an item line, without what may be around it.
fn item_id(line: &str) -> Option<&str> {
    let token = item_token(line)?.trim_end_matches([',', ';']);
    Some(token.trim_start_matches("~~").trim_end_matches("~~"))
}

// --- the computed view ---------------------------------------------------------

/// A stream's computed state (never stored).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamState {
    Done,
    Active,
    Ready,
    Waiting,
}

impl StreamState {
    pub fn as_str(self) -> &'static str {
        match self {
            StreamState::Done => "done",
            StreamState::Active => "active",
            StreamState::Ready => "ready",
            StreamState::Waiting => "waiting",
        }
    }
}

/// What the web UI's shared filters match on, JSON only (TCK-rxzg).
#[derive(Debug, Clone, Default)]
pub struct TicketFacets {
    pub theme: Option<String>,
    pub release: Option<i64>,
    pub parent: Option<String>,
    /// The legacy id the ticket was migrated from.
    pub was: Option<String>,
}

impl TicketFacets {
    fn of(ticket: &Ticket, parents: &HashMap<String, String>) -> TicketFacets {
        TicketFacets {
            theme: ticket.theme.clone(),
            release: ticket.release,
            parent: parents.get(&ticket.id).cloned(),
            was: ticket.was.clone(),
        }
    }
}

/// One open `todo` ticket in no stream.
#[derive(Debug, Clone)]
pub struct NoStreamTicket {
    pub id: String,
    pub title: String,
    /// Its spec is blank (TCK-ma7j).
    pub no_spec: bool,
    pub facets: TicketFacets,
}

/// One ticket as its stream sees it.
#[derive(Debug, Clone)]
pub struct StreamTicket {
    pub id: String,
    pub title: String,
    pub status: String,
    pub deleted: bool,
    pub assignee: Option<String>,
    /// The holder's lease ran out (TCK-6whs), so it is not a reason.
    pub lease_expired: bool,
    /// Why it cannot start (empty for a closed ticket), by the store's one
    /// readiness rule (TCK-sc5p).
    pub reasons: NotReadyReasons,
    /// In `todo` with a blank spec (TCK-ma7j).
    pub no_spec: bool,
    pub facets: TicketFacets,
}

impl StreamTicket {
    /// Closed for its stream: done, canceled, or soft-deleted.
    pub fn closed(&self) -> bool {
        self.deleted || TicketStatus::parse(&self.status).is_some_and(TicketStatus::is_closed)
    }
}

/// One stream with its computed state.
#[derive(Debug, Clone)]
pub struct StreamView {
    pub name: String,
    pub after: Vec<String>,
    pub tickets: Vec<StreamTicket>,
    pub state: StreamState,
    /// The streams this one (transitively) comes after that are not done.
    pub waiting_on: Vec<String>,
    /// The topological layer (0 = no `after`).
    pub wave: usize,
    pub claimed_by: Option<String>,
    pub claimed_at: Option<String>,
}

impl StreamView {
    pub fn done_count(&self) -> usize {
        self.tickets.iter().filter(|t| t.closed()).count()
    }

    /// The first ticket that is not closed.
    pub fn current(&self) -> Option<&StreamTicket> {
        self.tickets.iter().find(|t| !t.closed())
    }

    fn json(&self) -> Value {
        json!({
            "name": self.name,
            "after": self.after,
            "state": self.state.as_str(),
            "waiting_on": self.waiting_on,
            "wave": self.wave,
            "progress": { "done": self.done_count(), "total": self.tickets.len() },
            "current": self.current().map(|t| t.id.clone()),
            "claimed_by": self.claimed_by,
            "claimed_at": self.claimed_at,
            "tickets": self.tickets.iter().map(|t| json!({
                "id": t.id,
                "title": t.title,
                "status": t.status,
                "closed": t.closed(),
                "deleted": t.deleted,
                "assignee": t.assignee,
                "lease_expired": t.lease_expired,
                "blocked_by": t.reasons.blockers(),
                "blocking_questions": t.reasons.questions(),
                "no_spec": t.no_spec,
                "theme": t.facets.theme,
                "release": t.facets.release,
                "parent": t.facets.parent,
                "was": t.facets.was,
            })).collect::<Vec<_>>(),
        })
    }

    /// `state: <state>[ on …] · <done>/<total>[ · current <ID>][ · claimed by <who>]`.
    fn state_line(&self) -> String {
        let mut line = format!("state: {}", self.state.as_str());
        if self.state == StreamState::Waiting {
            line.push_str(&format!(" on {}", self.waiting_on.join(", ")));
        }
        line.push_str(&format!(" · {}/{}", self.done_count(), self.tickets.len()));
        if let Some(current) = self.current() {
            line.push_str(&format!(" · current {}", current.id));
        }
        if let Some(holder) = &self.claimed_by {
            line.push_str(&format!(" · claimed by {holder}"));
        }
        line
    }

    fn heading(&self) -> String {
        if self.after.is_empty() {
            format!("## {}", self.name)
        } else {
            format!("## {} after {}", self.name, self.after.join(", "))
        }
    }
}

/// All the streams, computed.
#[derive(Debug, Clone, Default)]
pub struct StreamsView {
    pub streams: Vec<StreamView>,
    /// Open `todo` tickets in no stream, board order.
    pub no_stream: Vec<NoStreamTicket>,
}

impl StreamsView {
    /// Stream names per topological layer, in their order inside a layer.
    pub fn waves(&self) -> Vec<Vec<String>> {
        let depth = self
            .streams
            .iter()
            .map(|s| s.wave)
            .max()
            .map_or(0, |d| d + 1);
        let mut waves = vec![Vec::new(); depth];
        for stream in &self.streams {
            if let Some(wave) = waves.get_mut(stream.wave) {
                wave.push(stream.name.clone());
            }
        }
        waves
    }

    pub fn stream(&self, name: &str) -> Option<&StreamView> {
        self.streams.iter().find(|s| s.name == name)
    }

    pub fn json(&self) -> Value {
        json!({
            "streams": self.streams.iter().map(StreamView::json).collect::<Vec<_>>(),
            "waves": self.waves(),
            "no_stream": self.no_stream.iter().map(|t| json!({
                "id": t.id,
                "title": t.title,
                "no_spec": t.no_spec,
                "theme": t.facets.theme,
                "release": t.facets.release,
                "parent": t.facets.parent,
                "was": t.facets.was,
            })).collect::<Vec<_>>(),
        })
    }

    /// The `ticket stream` markdown: the input format plus state lines.
    pub fn markdown(&self) -> String {
        let mut out = String::new();
        if self.streams.is_empty() {
            out.push_str(
                "# Streams · none — write them with `ticket stream set` (markdown on stdin)\n",
            );
        } else {
            let count =
                |state: StreamState| self.streams.iter().filter(|s| s.state == state).count();
            out.push_str(&format!(
                "# Streams · {}: {} done · {} active · {} ready · {} waiting\n",
                self.streams.len(),
                count(StreamState::Done),
                count(StreamState::Active),
                count(StreamState::Ready),
                count(StreamState::Waiting),
            ));
            for stream in &self.streams {
                out.push('\n');
                out.push_str(&stream.heading());
                out.push('\n');
                out.push_str(&stream.state_line());
                out.push('\n');
                let current = stream.current().map(|t| t.id.clone());
                for ticket in &stream.tickets {
                    out.push_str(&item_line(ticket, current.as_deref() == Some(&ticket.id)));
                    out.push('\n');
                }
            }
        }
        if !self.no_stream.is_empty() {
            out.push_str("\n# Todo in no stream\n");
            for ticket in &self.no_stream {
                let flag = if ticket.no_spec { " · no spec" } else { "" };
                out.push_str(&format!("- {}{flag} · {}\n", ticket.id, ticket.title));
            }
        }
        out.trim_end().to_string()
    }
}

/// `- <ID> · <status>[ · current][ · assignee: X[ (lease expired)]][ · blocked by A, B]
/// [ · waiting on blocking question Q][ · no spec] · <title>`
/// (a soft-deleted ticket: `- ~~<ID>~~ · deleted · <title>`).
fn item_line(ticket: &StreamTicket, current: bool) -> String {
    if ticket.deleted {
        return format!("- ~~{}~~ · deleted · {}", ticket.id, ticket.title);
    }
    let mut line = format!("- {} · {}", ticket.id, ticket.status);
    if current {
        line.push_str(" · current");
    }
    if let Some(holder) = &ticket.assignee {
        line.push_str(&format!(" · assignee: {holder}"));
        if ticket.lease_expired {
            line.push_str(" (lease expired)");
        }
    }
    for phrase in [
        ticket.reasons.blocked_phrase(),
        ticket.reasons.question_phrase(),
    ]
    .into_iter()
    .flatten()
    {
        line.push_str(&format!(" · {phrase}"));
    }
    if ticket.no_spec {
        line.push_str(" · no spec");
    }
    line.push_str(&format!(" · {}", ticket.title));
    line
}

/// Transitive `after` closure per stream (cycles are refused at set time;
/// the walk is guarded anyway).
fn ancestors(rows: &[(String, Vec<String>)]) -> HashMap<String, BTreeSet<String>> {
    let direct: HashMap<&str, &Vec<String>> = rows
        .iter()
        .map(|(name, after)| (name.as_str(), after))
        .collect();
    let mut out = HashMap::new();
    for (name, _) in rows {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut stack: Vec<&str> = direct
            .get(name.as_str())
            .map_or_else(Vec::new, |after| after.iter().map(String::as_str).collect());
        while let Some(next) = stack.pop() {
            if next == name || !seen.insert(next.to_string()) {
                continue;
            }
            if let Some(after) = direct.get(next) {
                stack.extend(after.iter().map(String::as_str));
            }
        }
        out.insert(name.clone(), seen);
    }
    out
}

/// The topological layer of each stream (`1 + max(layer(after))`).
fn layers(rows: &[(String, Vec<String>)]) -> HashMap<String, usize> {
    fn layer<'a>(
        name: &'a str,
        direct: &HashMap<&'a str, &'a Vec<String>>,
        memo: &mut HashMap<String, usize>,
        guard: &mut HashSet<String>,
    ) -> usize {
        if let Some(value) = memo.get(name) {
            return *value;
        }
        if !guard.insert(name.to_string()) {
            return 0; // a cycle (never stored) — break it
        }
        let value = direct.get(name).map_or(0, |after| {
            after
                .iter()
                .map(|other| layer(other, direct, memo, guard) + 1)
                .max()
                .unwrap_or(0)
        });
        memo.insert(name.to_string(), value);
        value
    }
    let direct: HashMap<&str, &Vec<String>> = rows
        .iter()
        .map(|(name, after)| (name.as_str(), after))
        .collect();
    let mut memo = HashMap::new();
    for (name, _) in rows {
        let mut guard = HashSet::new();
        layer(name, &direct, &mut memo, &mut guard);
    }
    memo
}

/// Compute the streams from the stored rows and the tickets' current
/// state.
pub fn streams_view(resolved: &ResolvedProject) -> Result<StreamsView, TicketError> {
    let rows = resolved.store.streams()?;
    view_of(resolved, &rows)
}

fn view_of(resolved: &ResolvedProject, rows: &[StreamRow]) -> Result<StreamsView, TicketError> {
    let parents = resolved.store.parents_by_child()?;
    let mut not_ready = resolved.store.not_ready()?;
    let mut placed: HashSet<String> = HashSet::new();
    let mut streams: Vec<StreamView> = Vec::with_capacity(rows.len());
    for row in rows {
        let mut tickets = Vec::with_capacity(row.tickets.len());
        for id in &row.tickets {
            placed.insert(id.clone());
            let Some(ticket) = resolved.store.get_ticket(id)? else {
                continue; // purged mid-read: the cascade drops the item
            };
            tickets.push(StreamTicket {
                id: ticket.id.clone(),
                title: ticket.title.clone(),
                status: ticket.status.clone(),
                deleted: ticket.deleted_at.is_some(),
                assignee: ticket.assignee.clone(),
                lease_expired: ticket.lease.as_ref().is_some_and(|lease| lease.expired()),
                no_spec: ticket.todo_without_spec(),
                reasons: not_ready.remove(id).unwrap_or_default(),
                facets: TicketFacets::of(&ticket, &parents),
            });
        }
        streams.push(StreamView {
            name: row.name.clone(),
            after: row.after.clone(),
            tickets,
            state: StreamState::Waiting,
            waiting_on: Vec::new(),
            wave: 0,
            claimed_by: row.claimed_by.clone(),
            claimed_at: row.claimed_at.clone(),
        });
    }
    let shape: Vec<(String, Vec<String>)> = rows
        .iter()
        .map(|row| (row.name.clone(), row.after.clone()))
        .collect();
    let ancestors = ancestors(&shape);
    let layers = layers(&shape);
    let done: HashSet<String> = streams
        .iter()
        .filter(|s| s.tickets.iter().all(StreamTicket::closed))
        .map(|s| s.name.clone())
        .collect();
    let order: Vec<String> = streams.iter().map(|s| s.name.clone()).collect();
    for stream in &mut streams {
        let empty = BTreeSet::new();
        let before = ancestors.get(&stream.name).unwrap_or(&empty);
        stream.waiting_on = order
            .iter()
            .filter(|name| before.contains(*name) && !done.contains(*name))
            .cloned()
            .collect();
        stream.wave = layers.get(&stream.name).copied().unwrap_or(0);
        let doing = stream
            .tickets
            .iter()
            .any(|t| !t.deleted && t.status == TicketStatus::Doing.as_str());
        stream.state = if done.contains(&stream.name) {
            StreamState::Done
        } else if doing || stream.claimed_by.is_some() {
            StreamState::Active
        } else if stream.waiting_on.is_empty() {
            StreamState::Ready
        } else {
            StreamState::Waiting
        };
    }
    let no_stream = resolved
        .store
        .list_tickets(&TicketFilter {
            statuses: vec![TicketStatus::Todo.as_str().to_string()],
            order: TicketOrder::Board,
            ..TicketFilter::default()
        })?
        .into_iter()
        .filter(|ticket| !placed.contains(&ticket.id))
        .map(|ticket| NoStreamTicket {
            no_spec: ticket.todo_without_spec(),
            facets: TicketFacets::of(&ticket, &parents),
            id: ticket.id,
            title: ticket.title,
        })
        .collect();
    Ok(StreamsView { streams, no_stream })
}

// --- commands ------------------------------------------------------------------

fn read_stdin() -> Result<String, TicketError> {
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot read the streams from stdin: {err}"),
        )
    })?;
    Ok(buf)
}

/// `ticket stream` (env wrapper).
pub fn cmd_stream_show(ctx: &CliContext) -> Result<Output, TicketError> {
    let resolved = resolve(ctx)?;
    stream_show_with(&resolved)
}

/// The streams in their input format with each one's state, progress,
/// current ticket and claimant; then the todo tickets in no stream.
pub fn stream_show_with(resolved: &ResolvedProject) -> Result<Output, TicketError> {
    let view = streams_view(resolved)?;
    Ok(Output::new(view.markdown(), view.json()))
}

/// `ticket stream set` (env wrapper): the streams on stdin.
pub fn cmd_stream_set(ctx: &CliContext) -> Result<Output, TicketError> {
    let input = read_stdin()?;
    let resolved = resolve(ctx)?;
    stream_set_with(&resolved, &input).map_err(|err| {
        let given: Vec<&str> = input.lines().filter_map(item_id).collect();
        read_id::suggest(err, &resolved, &given)
    })
}

/// The result of validating the parsed streams.
struct Checked {
    specs: Vec<StreamSpec>,
    warnings: Vec<String>,
    notes: Vec<String>,
    dropped: Vec<String>,
}

/// Validate `streams` against the project (SPEC §4.7 "Validation"):
/// every problem is collected, and any one refuses the whole input.
fn validate(resolved: &ResolvedProject, streams: &[ParsedStream]) -> Result<Checked, TicketError> {
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut dropped: Vec<String> = Vec::new();
    if streams.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "streams not saved — the input names no stream (`## <name>` headings with `- <ID>` \
             items); to delete the streams use `ticket stream clear`",
        ));
    }
    // Names: unique; `after` known and acyclic.
    let mut names: HashSet<&str> = HashSet::new();
    for stream in streams {
        if !names.insert(stream.name.as_str()) {
            errors.push(format!(
                "line {}: duplicate stream name {:?}",
                stream.line, stream.name
            ));
        }
    }
    for stream in streams {
        for after in &stream.after {
            if !names.contains(after.as_str()) {
                errors.push(format!(
                    "line {}: stream {} comes after unknown stream {:?}",
                    stream.line, stream.name, after
                ));
            }
        }
    }
    if let Some(cycle) = find_cycle(streams) {
        errors.push(format!(
            "the streams' `after` lists form a cycle: {}",
            cycle.join(" → ")
        ));
    }
    // Tickets: known, live (or already in a stream and since soft-deleted),
    // not an idea, in one stream only.
    let previously: HashSet<String> = resolved
        .store
        .streams()?
        .into_iter()
        .flat_map(|row| row.tickets)
        .collect();
    let mut placed: HashMap<String, (String, usize)> = HashMap::new();
    let mut specs: Vec<StreamSpec> = Vec::with_capacity(streams.len());
    for stream in streams {
        let mut tickets = Vec::with_capacity(stream.items.len());
        for item in &stream.items {
            let id = resolved.store.resolve_ticket_id(&item.id)?;
            let Some(ticket) = resolved.store.get_ticket(&id)? else {
                errors.push(format!("line {}: unknown ticket {}", item.line, item.id));
                continue;
            };
            if let Some((other, line)) = placed.get(&id) {
                let where_ = if *other == stream.name {
                    format!("listed twice in stream {other} (line {line})")
                } else {
                    format!("already in stream {other} (line {line}) — a ticket sits in one stream")
                };
                errors.push(format!("line {}: {id} is {where_}", item.line));
                continue;
            }
            placed.insert(id.clone(), (stream.name.clone(), item.line));
            if ticket.deleted_at.is_some() {
                if previously.contains(&id) {
                    notes.push(format!(
                        "dropped {id} from stream {}: the ticket is deleted",
                        stream.name
                    ));
                    dropped.push(id);
                } else {
                    errors.push(format!(
                        "line {}: {id} is deleted — restore it first (`ticket task {id} \
                         restore`) or leave it out",
                        item.line
                    ));
                }
                continue;
            }
            match TicketStatus::parse(&ticket.status) {
                Some(status) if status.is_closed() => warnings.push(format!(
                    "warning: {id} is {} — kept in stream {}; it counts as done",
                    ticket.status, stream.name
                )),
                Some(TicketStatus::Idea) => {
                    errors.push(format!(
                        "line {}: {id} is an idea — only backlog, todo and doing tickets can \
                         be in a stream (`ticket task {id} move backlog` first)",
                        item.line
                    ));
                    continue;
                }
                _ => {}
            }
            tickets.push(id);
        }
        specs.push(StreamSpec {
            name: stream.name.clone(),
            after: stream.after.clone(),
            tickets,
        });
    }
    if !errors.is_empty() {
        let message = format!(
            "streams not saved — {} problem{}:\n  {}",
            errors.len(),
            if errors.len() == 1 { "" } else { "s" },
            errors.join("\n  ")
        );
        return Err(
            TicketError::new(ErrorKind::Invalid, message).with_details(json!({ "errors": errors }))
        );
    }
    // Warnings: the streams contradict a `blocks` dependency.
    let shape: Vec<(String, Vec<String>)> = specs
        .iter()
        .map(|spec| (spec.name.clone(), spec.after.clone()))
        .collect();
    let before = ancestors(&shape);
    let position: HashMap<&str, (&str, usize)> = specs
        .iter()
        .flat_map(|spec| {
            spec.tickets
                .iter()
                .enumerate()
                .map(move |(index, id)| (id.as_str(), (spec.name.as_str(), index)))
        })
        .collect();
    let not_ready = resolved.store.not_ready()?;
    for spec in &specs {
        for (index, id) in spec.tickets.iter().enumerate() {
            for blocker in not_ready.get(id).map(|r| r.blockers()).unwrap_or_default() {
                let Some((other, other_index)) = position.get(blocker).copied() else {
                    continue;
                };
                let relation = if other == spec.name {
                    (other_index > index).then(|| format!("later in stream {other}"))
                } else if before
                    .get(&spec.name)
                    .is_some_and(|set| set.contains(other))
                {
                    None
                } else if before
                    .get(other)
                    .is_some_and(|set| set.contains(&spec.name))
                {
                    Some(format!("in stream {other}, which comes later"))
                } else {
                    Some(format!("in stream {other}, which runs in parallel"))
                };
                if let Some(relation) = relation {
                    warnings.push(format!(
                        "warning: {id} (stream {}) is blocked by {blocker}, {relation} — the streams \
                         contradict the dependency",
                        spec.name
                    ));
                }
            }
        }
    }
    let placed: HashSet<&str> = position.keys().copied().collect();
    let no_stream: Vec<String> = resolved
        .store
        .list_tickets(&TicketFilter {
            statuses: vec![TicketStatus::Todo.as_str().to_string()],
            order: TicketOrder::Board,
            ..TicketFilter::default()
        })?
        .into_iter()
        .map(|ticket| ticket.id)
        .filter(|id| !placed.contains(id.as_str()))
        .collect();
    if !no_stream.is_empty() {
        warnings.push(format!(
            "warning: {} todo ticket{} in no stream: {}",
            no_stream.len(),
            if no_stream.len() == 1 { " is" } else { "s are" },
            no_stream.join(", ")
        ));
    }
    Ok(Checked {
        specs,
        warnings,
        notes,
        dropped,
    })
}

/// A cycle in the `after` graph, as a closed path of names.
fn find_cycle(streams: &[ParsedStream]) -> Option<Vec<String>> {
    let direct: HashMap<&str, &Vec<String>> = streams
        .iter()
        .map(|s| (s.name.as_str(), &s.after))
        .collect();
    // 0 = unvisited, 1 = on the stack, 2 = finished.
    let mut mark: HashMap<&str, u8> = HashMap::new();
    for stream in streams {
        let start = stream.name.as_str();
        if mark.get(start).copied().unwrap_or(0) != 0 {
            continue;
        }
        let mut path: Vec<&str> = vec![start];
        let mut iters: Vec<usize> = vec![0];
        mark.insert(start, 1);
        while let Some(&node) = path.last() {
            let depth = path.len() - 1;
            let children = direct.get(node).map_or(&[][..], |v| v.as_slice());
            let next = iters[depth];
            if next >= children.len() {
                mark.insert(node, 2);
                path.pop();
                iters.pop();
                continue;
            }
            iters[depth] += 1;
            let child = children[next].as_str();
            if !direct.contains_key(child) {
                continue; // unknown stream: reported separately
            }
            match mark.get(child).copied().unwrap_or(0) {
                0 => {
                    mark.insert(child, 1);
                    path.push(child);
                    iters.push(0);
                }
                1 => {
                    let from = path.iter().position(|n| *n == child).unwrap_or(0);
                    let mut cycle: Vec<String> =
                        path[from..].iter().map(|n| (*n).to_string()).collect();
                    cycle.push(child.to_string());
                    return Some(cycle);
                }
                _ => {}
            }
        }
    }
    None
}

/// Replace the streams from `input` (validation → one transaction). Claims
/// of streams whose names survive are kept. Prints a summary line and the
/// new streams; warnings (closed tickets, contradicted dependencies,
/// todo tickets in no stream) ride stderr / `data.warnings` without changing
/// the exit code.
pub fn stream_set_with(resolved: &ResolvedProject, input: &str) -> Result<Output, TicketError> {
    let streams = parse_streams(input)?;
    let checked = validate(resolved, &streams)?;
    let dropped_claims = resolved.store.streams_replace(&checked.specs)?;
    events::emit(resolved, events::Change::stream());
    let mut notes = checked.notes;
    for claim in &dropped_claims {
        notes.push(format!(
            "dropped the claim of {} on stream {}: the stream is gone",
            claim.claimed_by, claim.stream
        ));
    }
    let view = streams_view(resolved)?;
    let tickets: usize = checked.specs.iter().map(|s| s.tickets.len()).sum();
    let summary = format!(
        "stream set · {} stream{} · {} ticket{}",
        checked.specs.len(),
        if checked.specs.len() == 1 { "" } else { "s" },
        tickets,
        if tickets == 1 { "" } else { "s" },
    );
    let mut data = view.json();
    if let Value::Object(map) = &mut data {
        map.insert("dropped".into(), json!(checked.dropped));
        map.insert(
            "dropped_claims".into(),
            json!(dropped_claims
                .iter()
                .map(|c| json!({ "stream": c.stream, "claimed_by": c.claimed_by }))
                .collect::<Vec<_>>()),
        );
    }
    let mut out = Output::new(format!("{summary}\n\n{}", view.markdown()), data).with_notes(notes);
    out.advisories = checked.warnings;
    Ok(out)
}

/// `ticket stream ready` (env wrapper).
pub fn cmd_stream_ready(ctx: &CliContext) -> Result<Output, TicketError> {
    let resolved = resolve(ctx)?;
    stream_ready_with(&resolved)
}

/// The streams in `ready` state (unclaimed first, then in their order).
pub fn stream_ready_with(resolved: &ResolvedProject) -> Result<Output, TicketError> {
    let view = streams_view(resolved)?;
    let mut ready: Vec<&StreamView> = view
        .streams
        .iter()
        .filter(|s| s.state == StreamState::Ready)
        .collect();
    ready.sort_by_key(|s| s.claimed_by.is_some());
    let data = json!({ "ready": ready.iter().map(|s| s.json()).collect::<Vec<_>>() });
    if ready.is_empty() {
        let line = if view.streams.is_empty() {
            "stream ready: none — there are no streams (`ticket stream set`)".to_string()
        } else {
            let count =
                |state: StreamState| view.streams.iter().filter(|s| s.state == state).count();
            format!(
                "stream ready: none — {} active · {} waiting · {} done",
                count(StreamState::Active),
                count(StreamState::Waiting),
                count(StreamState::Done)
            )
        };
        return Ok(Output::new(line, data));
    }
    let mut out = format!("# Ready streams · {}\n", ready.len());
    for stream in &ready {
        out.push_str(&format!(
            "- {} · {}/{}",
            stream.name,
            stream.done_count(),
            stream.tickets.len()
        ));
        if let Some(current) = stream.current() {
            let flag = if current.no_spec { " · no spec" } else { "" };
            out.push_str(&format!(
                " · current {}{flag} · {}",
                current.id, current.title
            ));
        }
        out.push('\n');
    }
    Ok(Output::new(out.trim_end().to_string(), data))
}

/// `ticket stream claim <stream>` (env wrapper).
pub fn cmd_stream_claim(stream: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let resolved = resolve(ctx)?;
    stream_claim_with(&resolved, stream)
}

/// Claim a stream for the current actor (strict: a claimed stream —
/// by anyone, you included — is a Conflict, exit 1).
pub fn stream_claim_with(resolved: &ResolvedProject, stream: &str) -> Result<Output, TicketError> {
    let actor = crate::actor::require(resolved)?;
    resolved
        .store
        .stream_claim(stream, &actor, &crate::clock::now_utc())?;
    events::emit(resolved, events::Change::stream());
    stream_output(
        resolved,
        stream,
        format!("stream claim · {stream} · claimed by {actor}"),
    )
}

/// `ticket stream release <stream>` (env wrapper).
pub fn cmd_stream_release(stream: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let resolved = resolve(ctx)?;
    stream_release_with(&resolved, stream)
}

/// Release your claim on a stream (compare-and-set on the claimant; an
/// unclaimed stream is a no-op, someone else's claim a Conflict).
pub fn stream_release_with(
    resolved: &ResolvedProject,
    stream: &str,
) -> Result<Output, TicketError> {
    let actor = crate::actor::require(resolved)?;
    let released = resolved.store.stream_release(stream, &actor)?;
    if released {
        events::emit(resolved, events::Change::stream());
    }
    let line = if released {
        format!("stream release · {stream} · released")
    } else {
        format!("stream release · {stream} · not claimed (nothing to release)")
    };
    let mut out = stream_output(resolved, stream, line)?;
    if let Value::Object(map) = &mut out.data {
        map.insert("released".into(), json!(released));
    }
    Ok(out)
}

/// A one-stream answer: `line`, then the stream's heading, state line and
/// items; `data.stream` is the stream's JSON.
fn stream_output(
    resolved: &ResolvedProject,
    stream: &str,
    line: String,
) -> Result<Output, TicketError> {
    let view = streams_view(resolved)?;
    let Some(found) = view.stream(stream) else {
        return Err(unknown_stream(stream));
    };
    let mut body = format!("{line}\n\n{}\n{}", found.heading(), found.state_line());
    let current = found.current().map(|t| t.id.clone());
    for ticket in &found.tickets {
        body.push('\n');
        body.push_str(&item_line(ticket, current.as_deref() == Some(&ticket.id)));
    }
    Ok(Output::new(body, json!({ "stream": found.json() })))
}

fn unknown_stream(stream: &str) -> TicketError {
    TicketError::new(
        ErrorKind::NotFound,
        format!("no stream {stream:?} — `ticket stream` lists them"),
    )
    .with_details(json!({ "stream": stream }))
}

/// `ticket stream clear` (env wrapper).
pub fn cmd_stream_clear(ctx: &CliContext) -> Result<Output, TicketError> {
    let resolved = resolve(ctx)?;
    stream_clear_with(&resolved)
}

/// Delete the streams (claims included).
pub fn stream_clear_with(resolved: &ResolvedProject) -> Result<Output, TicketError> {
    let removed = resolved.store.streams_clear()?;
    if removed > 0 {
        events::emit(resolved, events::Change::stream());
    }
    let line = if removed == 0 {
        "stream clear · there were no streams".to_string()
    } else {
        format!(
            "stream clear · {removed} stream{} removed",
            if removed == 1 { "" } else { "s" }
        )
    };
    Ok(Output::new(line, json!({ "removed": removed })))
}

// --- next --stream -------------------------------------------------------------

/// `ticket next --stream <S> [--claim] [--brief]`: the current ticket of
/// stream S, or nothing (exit 0, `data.id: null`, one explanatory line)
/// when the stream is done, waits on other streams, or its current ticket
/// is blocked, waits on a blocking question or is assigned to another
/// actor. It never
/// skips ahead inside the stream. `claim` claims the current ticket
/// (TCK-0137 — strict: a lost claim is exit 1, and no later ticket is
/// tried). TCK-6cbv: the project's clarify requests lead the notes, as
/// on `ticket next`.
pub fn next_stream_with(
    resolved: &mut ResolvedProject,
    stream: &str,
    brief: bool,
    claim: bool,
    ttl: Option<i64>,
) -> Result<Output, TicketError> {
    let out = next_stream_pick(resolved, stream, brief, claim, ttl)?;
    Ok(crate::task::order::Clarify::scan(resolved)?.attach(out))
}

/// [`next_stream_with`] without the clarify notes.
fn next_stream_pick(
    resolved: &mut ResolvedProject,
    stream: &str,
    brief: bool,
    claim: bool,
    ttl: Option<i64>,
) -> Result<Output, TicketError> {
    let actor = if claim {
        Some(crate::actor::require(resolved)?)
    } else {
        crate::actor::resolve(resolved)?
    };
    let view = streams_view(resolved)?;
    let Some(found) = view.stream(stream) else {
        return Err(unknown_stream(stream));
    };
    let nothing = |line: String, extra: Value| {
        let mut data = json!({ "id": null, "stream": stream, "state": found.state.as_str() });
        if let (Value::Object(map), Value::Object(more)) = (&mut data, extra) {
            map.extend(more);
        }
        Output::new(line, data)
    };
    let Some(current) = found.current() else {
        return Ok(nothing(
            format!("next: nothing — stream {stream} done"),
            json!({ "reason": "done" }),
        ));
    };
    if !found.waiting_on.is_empty() {
        return Ok(nothing(
            format!(
                "next: nothing — stream {stream} waits on {}",
                found.waiting_on.join(", ")
            ),
            json!({ "reason": "waiting", "waiting_on": found.waiting_on }),
        ));
    }
    if let Some(phrase) = current.reasons.blocked_phrase() {
        return Ok(nothing(
            format!(
                "next: nothing — {} (current in stream {stream}) is {phrase}",
                current.id
            ),
            json!({
                "reason": "blocked",
                "current": current.id,
                "blocked_by": current.reasons.blockers(),
            }),
        ));
    }
    if let Some(phrase) = current.reasons.question_phrase() {
        return Ok(nothing(
            format!(
                "next: nothing — {} (current in stream {stream}) is {phrase}",
                current.id
            ),
            json!({
                "reason": "question",
                "current": current.id,
                "questions": current.reasons.questions(),
            }),
        ));
    }
    if let (Some(holder), Some(phrase)) = (
        current.reasons.assignee(),
        current.reasons.assigned_phrase(),
    ) {
        if actor.as_deref() != Some(holder) {
            return Ok(nothing(
                format!(
                    "next: nothing — {} (current in stream {stream}) is {phrase}",
                    current.id
                ),
                json!({ "reason": "assigned", "current": current.id, "assignee": holder }),
            ));
        }
    }
    let id = current.id.clone();
    let advice = crate::task::picked_advice(&id, current.no_spec);
    let state = found.state.as_str();
    if let (true, Some(actor)) = (claim, actor.as_deref()) {
        let request = ClaimRequest {
            ttl: crate::lease::claim_ttl(resolved, actor, ttl)?,
            ..ClaimRequest::new(actor, ClaimMode::Ready)
        };
        let claimed = crate::task::claim_as(resolved, &id, &request)?;
        let out = view_of_ticket(resolved, &id, brief)?;
        let data = json!({
            "id": id,
            "stream": stream,
            "state": state,
            "claimed": true,
            "changed": claimed.data.get("changed").cloned().unwrap_or_else(|| json!([])),
            "view": out.data,
        });
        let mut next = Output::new(out.markdown, data)
            .with_notes(claimed.notes)
            .with_warnings(claimed.warnings)
            .with_advice(advice);
        next.raw = out.raw;
        return Ok(next);
    }
    let out = view_of_ticket(resolved, &id, brief)?;
    let data = json!({ "id": id, "stream": stream, "state": state, "view": out.data });
    let mut next = Output::new(out.markdown, data).with_advice(advice);
    next.raw = out.raw;
    Ok(next)
}

fn view_of_ticket(
    resolved: &mut ResolvedProject,
    id: &str,
    brief: bool,
) -> Result<Output, TicketError> {
    if brief {
        crate::brief::brief_with(resolved, id)
    } else {
        crate::task::show_with(resolved, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_after_lists_and_annotated_items_parse() {
        let input = "# Streams · 3\n\n## A\nstate: ready · 0/2\n- TCK-k3v9 · todo · Title one\n- tck-M7QA trailing words\n\n## B after A\n* TCK-p8dw\n\n## D after B, C\n1. TCK-x4hn\n- ~~TCK-2fxe~~ · deleted · gone\n\n# Todo in no stream\n- TCK-zzzz · loose\n";
        let streams = parse_streams(input).unwrap();
        assert_eq!(streams.len(), 3);
        assert_eq!(streams[0].name, "A");
        assert!(streams[0].after.is_empty());
        let ids: Vec<&str> = streams[0].items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["TCK-k3v9", "TCK-m7qa"]);
        assert_eq!(streams[1].after, ["A"]);
        assert_eq!(streams[1].items[0].id, "TCK-p8dw");
        assert_eq!(streams[2].after, ["B", "C"]);
        let ids: Vec<&str> = streams[2].items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            ["TCK-x4hn", "TCK-2fxe"],
            "items in no stream are ignored"
        );
        assert_eq!(streams[2].line, 11);
    }

    #[test]
    fn after_accepts_commas_spaces_and_dedupes() {
        let streams = parse_streams("## D after B,C  B\n").unwrap();
        assert_eq!(streams[0].after, ["B", "C"]);
        let streams = parse_streams("## D AFTER B\n").unwrap();
        assert_eq!(streams[0].after, ["B"]);
    }

    #[test]
    fn items_outside_streams_and_other_text_are_ignored() {
        let streams =
            parse_streams("intro text\n- TCK-k3v9\n### notes\n## A\nsome text\n").unwrap();
        assert_eq!(streams.len(), 1);
        assert!(streams[0].items.is_empty());
    }

    #[test]
    fn syntax_errors_name_the_line() {
        for (input, needle) in [
            ("## A b\n", "line 1"),
            ("## A after\n", "names no stream"),
            ("## bad.name\n", "invalid stream name"),
            ("##\n", "has no name"),
            ("## A after x.y\n", "invalid stream name"),
            ("## A\n- not-an-id\n", "line 2"),
            ("## A\n-\n", "line 2"),
        ] {
            let err = parse_streams(input).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Invalid, "{input:?}");
            assert!(err.message.contains(needle), "{input:?}: {}", err.message);
        }
    }

    #[test]
    fn cycles_are_found() {
        let streams = parse_streams("## A after C\n## B after A\n## C after B\n## E\n").unwrap();
        let cycle = find_cycle(&streams).unwrap();
        assert_eq!(cycle.first(), cycle.last());
        assert_eq!(cycle.len(), 4);
        let streams = parse_streams("## A after A\n").unwrap();
        assert_eq!(find_cycle(&streams).unwrap(), ["A", "A"]);
        let streams = parse_streams("## A\n## B after A\n## C after A\n## D after B, C\n").unwrap();
        assert!(find_cycle(&streams).is_none());
    }

    #[test]
    fn layers_and_ancestors_follow_the_after_graph() {
        let shape = vec![
            ("A".to_string(), vec![]),
            ("B".to_string(), vec!["A".to_string()]),
            ("C".to_string(), vec!["A".to_string()]),
            ("D".to_string(), vec!["B".to_string(), "C".to_string()]),
        ];
        let layer = layers(&shape);
        assert_eq!(layer["A"], 0);
        assert_eq!(layer["B"], 1);
        assert_eq!(layer["C"], 1);
        assert_eq!(layer["D"], 2);
        let before = ancestors(&shape);
        assert_eq!(
            before["D"].iter().cloned().collect::<Vec<_>>(),
            ["A", "B", "C"]
        );
        assert!(before["A"].is_empty());
    }
}
