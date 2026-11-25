//! The project's activity (TCK-9trw, SPEC §7): who did what, newest first —
//! the core of `GET /api/projects/{CODE}/activity`. No CLI surface: agents
//! ask `ticket changes`.
//!
//! **Read, not recorded.** An entry is a fact the project holds anyway: a
//! ticket's creation, an entry of its status history, an event of its
//! discussion or asset log, an event of the log of the document comments.
//! There is no table of them, so the past is there from the first day and
//! every clone shows the same. What nothing records (edits of the documents
//! and fields, links, the board order) has no entry.
//!
//! **One order.** [`Position`] is total, and a cursor is the position of the
//! last entry of a page. The facts are found without their payloads, put in
//! order, and only those of the page are read in full.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::actor;
use crate::doc_comment_log::{self, DocComment};
use crate::doc_comments::Places;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::project::resolution::ResolvedProject;
use crate::status_notes::StatusNote;
use crate::store::{ActivityTicket, EventLog};
use crate::{asset_log, discussion, render, task};

/// Entries of a page when the caller names no limit, and the most it may.
pub const DEFAULT_LIMIT: usize = 100;
pub const MAX_LIMIT: usize = 500;

/// How much of a text an entry holds, in characters.
const PREVIEW_WIDTH: usize = 160;

/// What an entry is. The order is the one of entries of one ticket in one
/// second: a question before its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Created,
    Moved,
    Question,
    Answered,
    Resolved,
    Comment,
    CommentClosed,
    Asset,
    DocComment,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Created,
        Kind::Moved,
        Kind::Question,
        Kind::Answered,
        Kind::Resolved,
        Kind::Comment,
        Kind::CommentClosed,
        Kind::Asset,
        Kind::DocComment,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Created => "created",
            Kind::Moved => "moved",
            Kind::Question => "question",
            Kind::Answered => "answered",
            Kind::Resolved => "resolved",
            Kind::Comment => "comment",
            Kind::CommentClosed => "comment-closed",
            Kind::Asset => "asset",
            Kind::DocComment => "doc-comment",
        }
    }

    pub fn parse(word: &str) -> Result<Kind, TicketError> {
        Kind::ALL
            .into_iter()
            .find(|kind| kind.as_str() == word)
            .ok_or_else(|| {
                invalid(format!(
                    "unknown kind {word:?} — one of: {}",
                    Kind::ALL.map(Kind::as_str).join(", ")
                ))
            })
    }

    /// The events of a ticket's log this is.
    fn ops(self, log: EventLog) -> &'static [&'static str] {
        match (log, self) {
            (EventLog::Discussion, Kind::Question) => &["question.add"],
            (EventLog::Discussion, Kind::Answered) => &["question.answer", "question.approve"],
            (EventLog::Discussion, Kind::Resolved) => &["question.resolve"],
            (EventLog::Discussion, Kind::Comment) => &["comment.add"],
            (EventLog::Discussion, Kind::CommentClosed) => &["comment.close"],
            (EventLog::Assets, Kind::Asset) => &["asset.add", "asset.replace"],
            _ => &[],
        }
    }
}

/// Whose entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActorFilter {
    /// Any agent's.
    Agents,
    /// This actor's, as recorded.
    Exactly(String),
}

impl ActorFilter {
    /// The bare `agent:` is every agent (no actor is recorded as that).
    pub fn parse(text: &str) -> Result<ActorFilter, TicketError> {
        if text == actor::AGENT_PREFIX {
            return Ok(ActorFilter::Agents);
        }
        actor::validate("actor", text)?;
        Ok(ActorFilter::Exactly(text.to_string()))
    }

    fn admits(&self, actor: Option<&str>) -> bool {
        actor.is_some_and(|actor| match self {
            ActorFilter::Agents => actor::is_agent(actor),
            ActorFilter::Exactly(wanted) => actor == wanted,
        })
    }
}

/// Where an entry is in the feed. Nothing else has the same one: `n` is the
/// place in the status history for a status entry, the log's counter for an
/// event, which its `eid` tells from any other.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    at: String,
    /// Empty for a document's.
    ticket: String,
    kind: Kind,
    /// Empty for a ticket's own.
    entity: String,
    n: i64,
    /// Empty for what no log holds.
    eid: String,
}

impl Position {
    /// The cursor: opaque, and safe in a URL.
    fn cursor(&self) -> String {
        let text = json!(self).to_string();
        text.bytes().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn parse(cursor: &str) -> Result<Position, TicketError> {
        let bytes: Option<Vec<u8>> = (0..cursor.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(cursor.get(at..at + 2)?, 16).ok())
            .collect();
        bytes
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or_else(|| {
                invalid(format!(
                    "cursor {cursor:?} is not one a page of activity ended with"
                ))
            })
    }
}

/// What to list.
#[derive(Debug, Clone, Default)]
pub struct ActivityQuery {
    /// One ticket's (any form of its id). Deleted is fine.
    pub ticket: Option<String>,
    /// Empty = every kind.
    pub kinds: Vec<Kind>,
    pub actor: Option<ActorFilter>,
    /// What comes after this.
    pub after: Option<Position>,
    /// `None` = [`DEFAULT_LIMIT`].
    pub limit: Option<usize>,
}

impl ActivityQuery {
    fn wants(&self, kind: Kind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }

    fn admits(&self, actor: Option<&str>) -> bool {
        self.actor
            .as_ref()
            .is_none_or(|wanted| wanted.admits(actor))
    }

    /// The operations of `log` that were asked for.
    fn ops(&self, log: EventLog) -> Vec<&'static str> {
        let kinds = Kind::ALL.into_iter().filter(|kind| self.wants(*kind));
        kinds.flat_map(|kind| kind.ops(log)).copied().collect()
    }
}

/// One entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub at: String,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The ticket is deleted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    /// The comment, question or asset; a document's path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    /// The comment or asset is no longer there.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
    /// The operation of the log's event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
    /// The comment, the question or the asset's name, as they are now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// What was said with it: the reason, the answer, the note of a close.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// A fact before it is read in full.
struct Fact {
    position: Position,
    source: Source,
}

enum Source {
    /// An entry of the status history of the ticket at this index; the
    /// creation is `None`.
    Status(usize, Option<usize>),
    /// An event of a ticket's log, by operation.
    Logged(EventLog, String),
    /// An event of the document log, by index.
    Document(usize),
}

/// What `query` asks for, newest first.
pub fn activity_with(
    resolved: &ResolvedProject,
    query: &ActivityQuery,
) -> Result<Output, TicketError> {
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(invalid(format!(
            "limit {limit} is out of range — 1 to {MAX_LIMIT}"
        )));
    }
    let mut notes = Vec::new();
    let mut documents = Documents::default();
    if query.ticket.is_none() && query.wants(Kind::DocComment) {
        // A broken log hides its own entries only.
        match Places::of(resolved).and_then(|places| places.activity()) {
            Ok((events, comments)) => documents = Documents::new(events, comments),
            Err(err) => notes.push(format!("comments on documents: {}", err.message)),
        }
    }
    let store = &resolved.store;
    let (rows, next) = store.reading(|| {
        let ticket = match &query.ticket {
            Some(raw) => {
                let id = store.resolve_ticket_id(raw)?;
                Some(task::require(resolved, &id)?.id)
            }
            None => None,
        };
        let tickets = store.activity_tickets(ticket.as_deref())?;
        let mut facts = status_facts(query, &tickets);
        logged_facts(resolved, query, ticket.as_deref(), &mut facts)?;
        documents.facts(query, &mut facts);
        if let Some(after) = &query.after {
            facts.retain(|fact| fact.position < *after);
        }
        facts.sort_unstable_by(|a, b| b.position.cmp(&a.position));
        let more = facts.len() > limit;
        facts.truncate(limit);
        let mut page = Page::new(resolved, &tickets, &documents);
        let rows = facts
            .iter()
            .map(|fact| page.entry(fact))
            .collect::<Result<Vec<Entry>, TicketError>>()?;
        let next = facts.last().filter(|_| more);
        Ok((rows, next.map(|fact| fact.position.cursor())))
    })?;
    let shown = rows.len();
    let mut data = json!({ "rows": rows, "next": next });
    // As in the changes panel: an invalid `TICKET_ACTOR` fails writes, not this.
    if let (Ok(Some(actor)), Value::Object(map)) = (resolved.actor(), &mut data) {
        map.insert("actor".into(), json!(actor));
    }
    Ok(Output::new(
        format!(
            "activity: {shown} {}\n",
            if shown == 1 { "entry" } else { "entries" }
        ),
        data,
    )
    .with_notes(notes))
}

/// The creations and the moves. A ticket's first status entry is its
/// creation; one without any has a creation only.
fn status_facts(query: &ActivityQuery, tickets: &[ActivityTicket]) -> Vec<Fact> {
    let (created, moved) = (query.wants(Kind::Created), query.wants(Kind::Moved));
    let until = query.after.as_ref().map(|after| after.at.as_str());
    let mut facts = Vec::new();
    for (index, ticket) in tickets.iter().enumerate() {
        let mut add = |kind: Kind, at: &str, by: Option<&str>, step: usize| {
            if until.is_some_and(|until| at > until) || !query.admits(by) {
                return;
            }
            facts.push(Fact {
                position: Position {
                    at: at.to_string(),
                    ticket: ticket.id.clone(),
                    kind,
                    entity: String::new(),
                    n: step as i64,
                    eid: String::new(),
                },
                source: Source::Status(index, (step > 0).then_some(step)),
            });
        };
        if created {
            let first = ticket.history.first();
            let by = first.and_then(|entry| entry.actor.as_deref());
            add(Kind::Created, &ticket.created_at, by, 0);
        }
        if moved {
            for (step, entry) in ticket.history.iter().enumerate().skip(1) {
                add(Kind::Moved, &entry.at, entry.actor.as_deref(), step);
            }
        }
    }
    facts
}

fn logged_facts(
    resolved: &ResolvedProject,
    query: &ActivityQuery,
    ticket: Option<&str>,
    facts: &mut Vec<Fact>,
) -> Result<(), TicketError> {
    let until = query.after.as_ref().map(|after| after.at.as_str());
    for log in [EventLog::Discussion, EventLog::Assets] {
        let found = resolved.store.activity_events(
            log,
            &query.ops(log),
            ticket,
            until,
            query.actor.as_ref(),
        )?;
        facts.extend(found.into_iter().filter_map(|event| {
            let kind = Kind::ALL
                .into_iter()
                .find(|kind| kind.ops(log).contains(&event.op.as_str()))?;
            Some(Fact {
                position: Position {
                    at: event.at,
                    ticket: event.ticket,
                    kind,
                    entity: event.entity,
                    n: event.n,
                    eid: event.eid,
                },
                source: Source::Logged(log, event.op),
            })
        }));
    }
    Ok(())
}

/// The log of the document comments: its adds and closes.
#[derive(Default)]
struct Documents {
    /// With the index of the comment in `comments`.
    events: Vec<(doc_comment_log::Event, usize)>,
    comments: Vec<DocComment>,
}

impl Documents {
    fn new(events: Vec<doc_comment_log::Event>, comments: Vec<DocComment>) -> Documents {
        use doc_comment_log::Op;
        let by_id: HashMap<&str, usize> = comments
            .iter()
            .enumerate()
            .map(|(index, comment)| (comment.id.as_str(), index))
            .collect();
        let events = events
            .into_iter()
            .filter(|event| matches!(event.op, Op::Add { .. } | Op::Close { .. }))
            // A close without its add waits for it.
            .filter_map(|event| {
                let comment = *by_id.get(event.id.as_str())?;
                Some((event, comment))
            })
            .collect();
        Documents { events, comments }
    }

    fn facts(&self, query: &ActivityQuery, facts: &mut Vec<Fact>) {
        for (index, (event, comment)) in self.events.iter().enumerate() {
            let Some(comment) = self.comments.get(*comment) else {
                continue;
            };
            if !query.admits(event.by.as_deref()) {
                continue;
            }
            facts.push(Fact {
                position: Position {
                    at: event.at.clone(),
                    ticket: String::new(),
                    kind: Kind::DocComment,
                    entity: comment.path.clone(),
                    n: event.n,
                    eid: event.eid.clone(),
                },
                source: Source::Document(index),
            });
        }
    }
}

/// What the entries of one page are read from.
struct Page<'a> {
    resolved: &'a ResolvedProject,
    tickets: &'a [ActivityTicket],
    by_id: HashMap<&'a str, usize>,
    documents: &'a Documents,
    /// The reasons of the tickets met so far.
    reasons: HashMap<usize, Vec<StatusNote>>,
}

impl<'a> Page<'a> {
    fn new(
        resolved: &'a ResolvedProject,
        tickets: &'a [ActivityTicket],
        documents: &'a Documents,
    ) -> Page<'a> {
        let by_id = tickets
            .iter()
            .enumerate()
            .map(|(index, ticket)| (ticket.id.as_str(), index))
            .collect();
        Page {
            resolved,
            tickets,
            by_id,
            documents,
            reasons: HashMap::new(),
        }
    }

    fn entry(&mut self, fact: &Fact) -> Result<Entry, TicketError> {
        let position = &fact.position;
        let ticket = self
            .by_id
            .get(position.ticket.as_str())
            .and_then(|index| self.tickets.get(*index));
        let some = |text: &str| (!text.is_empty()).then(|| text.to_string());
        let mut entry = Entry {
            at: position.at.clone(),
            kind: position.kind,
            ticket: some(&position.ticket),
            title: ticket.map(|ticket| ticket.title.clone()),
            deleted: ticket.is_some_and(|ticket| ticket.deleted),
            actor: None,
            entity: some(&position.entity),
            removed: false,
            op: None,
            text: None,
            note: None,
            from: None,
            to: None,
        };
        match &fact.source {
            Source::Status(index, step) => self.status(*index, *step, &mut entry)?,
            Source::Logged(log, op) => {
                entry.op = Some(op.clone());
                match log {
                    EventLog::Discussion => self.discussion(position, &mut entry)?,
                    EventLog::Assets => self.asset(position, &mut entry)?,
                }
            }
            Source::Document(index) => self.document(*index, &mut entry),
        }
        Ok(entry)
    }

    fn status(
        &mut self,
        index: usize,
        step: Option<usize>,
        entry: &mut Entry,
    ) -> Result<(), TicketError> {
        let Some(ticket) = self.tickets.get(index) else {
            return Ok(());
        };
        let history = &ticket.history;
        let Some(status) = history.get(step.unwrap_or(0)) else {
            return Ok(());
        };
        entry.actor = status.actor.clone();
        if let Some(step) = step {
            entry.from = history.get(step - 1).map(|before| before.status.clone());
            entry.to = Some(status.status.clone());
        }
        let notes = match self.reasons.entry(index) {
            std::collections::hash_map::Entry::Occupied(found) => found.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let store = &self.resolved.store;
                slot.insert(store.status_notes_on(&ticket.id, history)?)
            }
        };
        let reasons: Vec<&str> = notes
            .iter()
            .filter(|note| note.status == status.status && note.since == status.at)
            .map(|note| note.text.as_str())
            .collect();
        entry.note = (!reasons.is_empty()).then(|| reasons.join("\n"));
        Ok(())
    }

    fn discussion(&self, position: &Position, entry: &mut Entry) -> Result<(), TicketError> {
        use discussion::Op;
        let store = &self.resolved.store;
        let event = store.activity_discussion_event(&position.ticket, &position.eid)?;
        if matches!(position.kind, Kind::Comment | Kind::CommentClosed) {
            if let Some((text, removed)) = store.activity_comment(&event.id)? {
                entry.removed = removed;
                // Whoever removed it does not want it read.
                entry.text = (!removed).then(|| preview(&text));
            }
        } else {
            let text = store.activity_question(&event.id)?;
            entry.text = text.as_deref().map(preview);
        }
        match &event.op {
            Op::QuestionAnswer { text } => entry.note = Some(preview(text)),
            Op::QuestionApprove { suggestion, .. } => {
                let body = store.activity_question_body(&position.ticket, &event)?;
                entry.note = body
                    .as_ref()
                    .zip(usize::try_from(suggestion - 1).ok())
                    .and_then(|(body, index)| body.suggestions.get(index))
                    .map(|option| preview(&option.text));
            }
            _ => {}
        }
        entry.actor = event.by;
        Ok(())
    }

    fn asset(&self, position: &Position, entry: &mut Entry) -> Result<(), TicketError> {
        let store = &self.resolved.store;
        let event: asset_log::Event =
            store.activity_asset_event(&position.ticket, &position.eid)?;
        if let Some((name, removed)) = store.activity_asset(&event.id)? {
            entry.removed = removed;
            entry.text = Some(name);
        }
        entry.actor = event.by;
        Ok(())
    }

    fn document(&self, index: usize, entry: &mut Entry) {
        use crate::eventlog::LogOp;
        let Some((event, comment)) = self.documents.events.get(index) else {
            return;
        };
        entry.actor = event.by.clone();
        entry.op = Some(event.op.name().to_string());
        if let doc_comment_log::Op::Close { note } = &event.op {
            entry.note = note.as_deref().map(preview);
        }
        if let Some(comment) = self.documents.comments.get(*comment) {
            entry.removed = comment.deleted_at.is_some();
            entry.text = (!entry.removed).then(|| preview(&comment.text));
        }
    }
}

/// The first characters of a text, on one line.
fn preview(text: &str) -> String {
    render::preview_at(text.trim(), PREVIEW_WIDTH)
}

fn invalid(message: String) -> TicketError {
    TicketError::new(ErrorKind::Invalid, message)
}
