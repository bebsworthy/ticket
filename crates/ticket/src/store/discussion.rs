//! Discussion event storage (TCK-0131, schema v13): the `discussion_events`
//! set (one row per event, the canonical line kept verbatim), the
//! `discussion_aliases` map (legacy `c-000123`/`q-000045` → the random id),
//! and the fold persistence that keeps the `comments`/`questions`/
//! `suggestions` rows a cache of the log.
//!
//! **Invariant:** for every ticket, the comment and question rows equal
//! `discussion::fold(events)` — except the anchors (`from_lc`, `to_lc`,
//! `target_revision`, `drifted`, `src_text`), which are local re-anchoring
//! cache and never logged. Local ops append ONE event and re-apply the fold
//! in the same transaction (so a local write equals a replayed one by
//! construction); a replay inserts unknown eids and re-applies the fold.
//! Rows are upserted in place — never deleted and reinserted — so the SSE
//! watcher's rowid sweeps and fingerprints see real deltas only.
//!
//! **Backfill**: rows with no `add` event (a pre-v13 database, a raw-SQL
//! fixture) get the minimal event sequence that folds back to them
//! ([`crate::discussion::backfill_events`]); legacy-shaped ids are re-keyed
//! to content-derived ids with an alias. The v13 migration runs it for the
//! whole database; every local op and replay runs it for its ticket first.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};

use crate::clock::now_utc;
use crate::comments::reanchor;
use crate::discussion::{
    self, backfill_events, derive_id, fold, id_len, Event, FoldComment, FoldQuestion, FoldState,
    LegacyComment, LegacyQuestion, Op,
};
use crate::error::{ErrorKind, TicketError};
use crate::model::{Comment, Ticket};

use super::comments::stored_target;
use super::tickets::require_ticket;
use super::{ContentTarget, Store};

/// How many draws an id allocation tries before failing, and how often a
/// reject widens the suffix by one character (the TCK-0128 rule).
const DRAW_ATTEMPTS: usize = 64;
const DRAW_WIDEN_EVERY: usize = 8;

/// What one replay changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayReport {
    /// Events new to the database.
    pub inserted: usize,
    /// Stale resolves that became visible with this replay:
    /// `(question id, resolve eid)`.
    pub stale_resolves: Vec<(String, String)>,
    /// TCK-sydn: edits that met an already-resolved question and became
    /// visible with this replay: `(question id, edit eid)`.
    pub stale_edits: Vec<(String, String)>,
}

impl Store {
    /// The ticket's events in fold order.
    pub fn discussion_events(&self, ticket: &str) -> Result<Vec<Event>, TicketError> {
        ticket_events_tx(&self.conn, ticket)
    }

    /// Every ticket's eid set in one read (the batched sync audit input —
    /// one query per pass, never one per ticket).
    pub fn discussion_eids_all(&self) -> Result<HashMap<String, HashSet<String>>, TicketError> {
        let mut stmt = self
            .conn
            .prepare("SELECT ticket, eid FROM discussion_events")?;
        let mut out: HashMap<String, HashSet<String>> = HashMap::new();
        let rows = stmt.query_map((), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (ticket, eid) = row?;
            out.entry(ticket).or_default().insert(eid);
        }
        Ok(out)
    }

    /// Insert `events` (any order, duplicates allowed) into the ticket's
    /// log and re-apply the fold — one `BEGIN IMMEDIATE`. Already-known
    /// eids are skipped; when nothing is new, nothing is written. A fold
    /// error (an id collision) is a Conflict and writes nothing.
    pub fn replay_discussion(
        &self,
        ticket_id: &str,
        events: &[Event],
    ) -> Result<ReplayReport, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            backfill_ticket_tx(conn, ticket_id)?;
            let known = ticket_events_tx(conn, ticket_id)?;
            let known_eids: HashSet<&str> = known.iter().map(|e| e.eid.as_str()).collect();
            let fresh: Vec<Event> = discussion::sort_dedupe(
                events
                    .iter()
                    .filter(|event| !known_eids.contains(event.eid.as_str()))
                    .cloned(),
            );
            if fresh.is_empty() {
                return Ok(ReplayReport::default());
            }
            let before = fold(&known).map_err(conflict)?;
            let mut all = known.clone();
            all.extend(fresh.iter().cloned());
            let after = fold(&all).map_err(conflict)?;
            for event in &fresh {
                insert_event_tx(conn, ticket_id, event)?;
            }
            apply_fold_tx(conn, &ticket, &after)?;
            // `modified_at` rises to the newest imported stamp — never
            // lowered, never "now", so clones agree.
            if let Some(newest) = fresh.iter().map(|e| e.at.as_str()).max() {
                conn.execute(
                    "UPDATE tickets SET modified_at = ?1 WHERE id = ?2 AND modified_at < ?1",
                    params![newest, ticket_id],
                )?;
            }
            let newly = |before: &[(String, String)], after: &[(String, String)]| {
                let known: HashSet<&(String, String)> = before.iter().collect();
                after
                    .iter()
                    .filter(|entry| !known.contains(entry))
                    .cloned()
                    .collect()
            };
            Ok(ReplayReport {
                inserted: fresh.len(),
                stale_resolves: newly(&before.stale_resolves, &after.stale_resolves),
                stale_edits: newly(&before.stale_edits, &after.stale_edits),
            })
        })();
        self.finish_tx(result)
    }

    /// Backfill every row that has no `add` event (the v13 migration's
    /// body; tests that seed raw SQL call it to reach the migrated state).
    #[doc(hidden)]
    pub fn backfill_discussion(&self) -> Result<(), TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = backfill_tx(conn);
        self.finish_tx(result)
    }

    /// The canonical comment id `raw` names on `ticket`: the row's own id,
    /// or the alias target of a legacy id; else the canonical spelling
    /// (the caller's NotFound names it).
    pub fn resolve_comment_id(&self, ticket: &str, raw: &str) -> Result<String, TicketError> {
        resolve_id_tx(&self.conn, ticket, raw, "comments")
    }

    /// [`Store::resolve_comment_id`] for questions.
    pub fn resolve_question_id(&self, ticket: &str, raw: &str) -> Result<String, TicketError> {
        resolve_id_tx(&self.conn, ticket, raw, "questions")
    }
}

fn conflict(message: String) -> TicketError {
    TicketError::new(ErrorKind::Conflict, message)
}

/// Resolve a typed id inside or outside a transaction.
pub(super) fn resolve_id_tx(
    conn: &Connection,
    ticket: &str,
    raw: &str,
    table: &str,
) -> Result<String, TicketError> {
    let id = discussion::canonical_id(raw);
    let exists: bool = conn.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE ticket = ?1 AND id = ?2)"),
        params![ticket, id],
        |row| row.get(0),
    )?;
    if exists {
        return Ok(id);
    }
    let target: Option<String> = conn
        .query_row(
            "SELECT new FROM discussion_aliases WHERE ticket = ?1 AND old = ?2",
            params![ticket, id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(target.unwrap_or(id))
}

/// The ticket's events, fold order. Stored lines are canonical; a line the
/// codec cannot read back is a storage fault.
pub(super) fn ticket_events_tx(conn: &Connection, ticket: &str) -> Result<Vec<Event>, TicketError> {
    let mut stmt =
        conn.prepare("SELECT line FROM discussion_events WHERE ticket = ?1 ORDER BY at, n, eid")?;
    let lines = stmt
        .query_map(params![ticket], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    parse_lines(ticket, &lines)
}

/// Stored event lines, parsed back in their order.
pub(super) fn parse_lines(ticket: &str, lines: &[String]) -> Result<Vec<Event>, TicketError> {
    lines
        .iter()
        .map(|line| {
            discussion::parse_line(line).map_err(|err| {
                TicketError::new(
                    ErrorKind::Storage,
                    format!("stored discussion event of {ticket} is unreadable: {err}"),
                )
            })
        })
        .collect()
}

/// Insert one event (idempotent on `(ticket, eid)`); `true` when new.
pub(super) fn insert_event_tx(
    conn: &Connection,
    ticket: &str,
    event: &Event,
) -> Result<bool, TicketError> {
    let line = event.line();
    let changed = conn.execute(
        "INSERT OR IGNORE INTO discussion_events (ticket, eid, entity, at, n, op, line) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            ticket,
            event.eid,
            event.id,
            event.at,
            event.n,
            event.op.name(),
            line.trim_end_matches('\n')
        ],
    )?;
    Ok(changed == 1)
}

/// Append one local event for `id` (stamped by the hybrid clock above
/// `floor`), re-apply the fold, and return the event plus the new state —
/// inside the caller's transaction.
pub(super) fn append_local_tx(
    conn: &Connection,
    ticket: &Ticket,
    id: &str,
    floor: &str,
    by: Option<&str>,
    op: Op,
) -> Result<(Event, FoldState), TicketError> {
    let mut appended = append_batch_tx(conn, ticket, floor, by, vec![(id.to_string(), op)])?;
    let state = appended.1;
    let event = appended.0.pop().ok_or_else(|| {
        TicketError::new(ErrorKind::Storage, "discussion append produced no event")
    })?;
    Ok((event, state))
}

/// Append several local events sharing ONE `at` (a `question add` batch:
/// consecutive `n`, batch order preserved), then re-apply the fold.
/// TCK-0137: every event carries `by` (the writer's actor, or null).
pub(super) fn append_batch_tx(
    conn: &Connection,
    ticket: &Ticket,
    floor: &str,
    by: Option<&str>,
    ops: Vec<(String, Op)>,
) -> Result<(Vec<Event>, FoldState), TicketError> {
    let mut stmt = conn.prepare("SELECT at, n FROM discussion_events WHERE ticket = ?1")?;
    let stamps = stmt
        .query_map(params![ticket.id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, i64)>>>()?;
    let (at, first_n) = discussion::next_stamp(&stamps, floor, &now_utc());
    let mut events = Vec::with_capacity(ops.len());
    for (offset, (id, op)) in ops.into_iter().enumerate() {
        let event = Event::new(
            &at,
            first_n + offset as i64,
            &id,
            by.map(str::to_string),
            op,
        );
        insert_event_tx(conn, &ticket.id, &event)?;
        events.push(event);
    }
    let all = ticket_events_tx(conn, &ticket.id)?;
    let state = fold(&all).map_err(|message| TicketError::new(ErrorKind::Storage, message))?;
    apply_fold_tx(conn, ticket, &state)?;
    Ok((events, state))
}

/// The current fold of a ticket (the `resolve` basis lookup).
pub(super) fn fold_tx(conn: &Connection, ticket: &str) -> Result<FoldState, TicketError> {
    let events = ticket_events_tx(conn, ticket)?;
    fold(&events).map_err(|message| TicketError::new(ErrorKind::Storage, message))
}

/// Draw a fresh `<prefix>-<suffix>` id inside the caller's transaction
/// (TCK-0128's generator): rejected and redrawn when the suffix is all
/// digits or the id is already a row, an alias (either side) or an event
/// entity; every [`DRAW_WIDEN_EVERY`] rejects add a character.
pub(super) fn draw_id_tx(
    conn: &Connection,
    prefix: &str,
    draw: &dyn Fn() -> Result<u64, TicketError>,
) -> Result<String, TicketError> {
    let count: i64 = conn.query_row(
        "SELECT (SELECT COUNT(*) FROM comments) + (SELECT COUNT(*) FROM questions)",
        (),
        |row| row.get(0),
    )?;
    let mut len = id_len(count.max(0) as u64);
    let mut rejects = 0usize;
    for _ in 0..DRAW_ATTEMPTS {
        let suffix = crate::ids::draw_suffix(draw()?, len);
        let id = format!("{prefix}-{suffix}");
        if crate::ids::is_hash_suffix(&suffix) && !id_taken(conn, &id)? {
            return Ok(id);
        }
        rejects += 1;
        if rejects.is_multiple_of(DRAW_WIDEN_EVERY) {
            len += 1;
        }
    }
    Err(TicketError::new(
        ErrorKind::Conflict,
        format!("could not allocate a free {prefix}- id after {DRAW_ATTEMPTS} draws; retry"),
    ))
}

fn id_taken(conn: &Connection, id: &str) -> Result<bool, TicketError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM comments WHERE id = ?1) \
         OR EXISTS(SELECT 1 FROM questions WHERE id = ?1) \
         OR EXISTS(SELECT 1 FROM discussion_aliases WHERE old = ?1 OR new = ?1) \
         OR EXISTS(SELECT 1 FROM discussion_events WHERE entity = ?1)",
        params![id],
        |row| row.get(0),
    )?)
}

/// Upsert the fold into the rows of `ticket` (see the module docs: anchors
/// are never touched on an existing row; a new comment lands verbatim when
/// its `rev` is the current document hash, else re-anchors once with the
/// event's positions as hints). Reindexes FTS when any searchable text
/// changed.
pub(super) fn apply_fold_tx(
    conn: &Connection,
    ticket: &Ticket,
    state: &FoldState,
) -> Result<(), TicketError> {
    let mut reindex = false;
    for comment in &state.comments {
        reindex |= apply_comment(conn, ticket, comment)?;
    }
    for question in &state.questions {
        reindex |= apply_question(conn, ticket, question)?;
    }
    if reindex {
        super::fts::reindex_ticket_in_tx(conn, &ticket.id)?;
    }
    Ok(())
}

/// Existing comment cache columns the fold owns.
struct CommentCache {
    date: String,
    created_at: Option<String>,
    created_n: i64,
    text: String,
    status: String,
    deleted_at: Option<String>,
    actor: Option<String>,
}

fn apply_comment(
    conn: &Connection,
    ticket: &Ticket,
    comment: &FoldComment,
) -> Result<bool, TicketError> {
    let existing: Option<CommentCache> = conn
        .query_row(
            "SELECT date, created_at, created_n, text, status, deleted_at, actor FROM comments \
             WHERE id = ?1 AND ticket = ?2",
            params![comment.id, ticket.id],
            |row| {
                Ok(CommentCache {
                    date: row.get(0)?,
                    created_at: row.get(1)?,
                    created_n: row.get(2)?,
                    text: row.get(3)?,
                    status: row.get(4)?,
                    deleted_at: row.get(5)?,
                    actor: row.get(6)?,
                })
            },
        )
        .optional()?;
    if let Some(was) = &comment.was {
        record_alias_tx(conn, &ticket.id, was, &comment.id)?;
    }
    match existing {
        Some(row) => {
            let same = row.date == comment.date
                && row.created_at.as_deref() == Some(comment.created_at.as_str())
                && row.created_n == comment.created_n
                && row.text == comment.text
                && row.status == comment.status
                && row.deleted_at == comment.deleted_at
                && row.actor == comment.actor;
            if same {
                return Ok(false);
            }
            conn.execute(
                "UPDATE comments SET date = ?1, created_at = ?2, created_n = ?3, text = ?4, \
                 status = ?5, deleted_at = ?6, actor = ?8 WHERE id = ?7",
                params![
                    comment.date,
                    comment.created_at,
                    comment.created_n,
                    comment.text,
                    comment.status,
                    comment.deleted_at,
                    comment.id,
                    comment.actor
                ],
            )?;
            Ok(row.text != comment.text || row.deleted_at != comment.deleted_at)
        }
        None => {
            let target = ContentTarget::parse(&comment.target).unwrap_or(ContentTarget::Desc);
            let (current_hash, doc) = (target.hash(ticket), target.document(ticket));
            let (from, to, revision, drifted) = if comment.rev == current_hash {
                (
                    comment.from.clone(),
                    comment.to.clone(),
                    comment.rev.clone(),
                    false,
                )
            } else {
                // Re-anchor once against the current document, the event's
                // positions as hints (the old position is read from the
                // current map).
                let probe = Comment {
                    id: comment.id.clone(),
                    ticket: ticket.id.clone(),
                    date: comment.date.clone(),
                    target: comment.target.clone(),
                    target_revision: comment.rev.clone(),
                    from_lc: comment.from.clone(),
                    to_lc: comment.to.clone(),
                    src_text: comment.src.clone(),
                    text: comment.text.clone(),
                    status: comment.status.clone(),
                    drifted: false,
                    deleted_at: comment.deleted_at.clone(),
                    actor: comment.actor.clone(),
                };
                let report = reanchor(doc, doc, std::slice::from_ref(&probe));
                match report.outcomes.first() {
                    Some(outcome) => (
                        outcome.from_lc.clone(),
                        outcome.to_lc.clone(),
                        outcome.target_revision.clone(),
                        outcome.drifted,
                    ),
                    None => (
                        comment.from.clone(),
                        comment.to.clone(),
                        comment.rev.clone(),
                        true,
                    ),
                }
            };
            let (stored_target, stored_doc) = stored_target(target);
            conn.execute(
                "INSERT INTO comments (id, ticket, date, created_at, created_n, target, \
                 target_revision, from_lc, to_lc, src_text, text, status, drifted, deleted_at, \
                 actor, doc) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, \
                 ?14, ?15, ?16)",
                params![
                    comment.id,
                    ticket.id,
                    comment.date,
                    comment.created_at,
                    comment.created_n,
                    stored_target,
                    revision,
                    from,
                    to,
                    comment.src,
                    comment.text,
                    comment.status,
                    i64::from(drifted),
                    comment.deleted_at,
                    comment.actor,
                    stored_doc
                ],
            )?;
            Ok(true)
        }
    }
}

/// Existing question cache columns the fold owns.
#[derive(PartialEq, Eq)]
struct QuestionCache {
    date: String,
    created_n: i64,
    status: String,
    question: String,
    answer_date: Option<String>,
    answer_text: Option<String>,
    revised_at: Option<String>,
    actors: [Option<String>; 4],
    /// TCK-97av: context, recommended, default, blocking, multiple.
    context: Option<String>,
    recommended: Option<i64>,
    default: Option<i64>,
    blocking: bool,
    multiple: bool,
    /// TCK-sydn: edited_at, edited_by.
    edited_at: Option<String>,
    edited_by: Option<String>,
    /// TCK-6cbv: clarify_at, clarify_note, clarify_by.
    clarify: [Option<String>; 3],
}

impl QuestionCache {
    fn of(question: &FoldQuestion) -> QuestionCache {
        QuestionCache {
            date: question.date.clone(),
            created_n: question.created_n,
            status: question.status.clone(),
            question: question.text.clone(),
            answer_date: question.answer_date.clone(),
            answer_text: question.answer_text.clone(),
            revised_at: question.revised_at.clone(),
            actors: [
                question.asked_by.clone(),
                question.answered_by.clone(),
                question.resolved_by.clone(),
                question.revised_by.clone(),
            ],
            context: question.context.clone(),
            recommended: question.recommended,
            default: question.default,
            blocking: question.blocking,
            multiple: question.multiple,
            edited_at: question.edited_at.clone(),
            edited_by: question.edited_by.clone(),
            clarify: match &question.clarify {
                Some(clarify) => [
                    Some(clarify.at.clone()),
                    clarify.note.clone(),
                    clarify.by.clone(),
                ],
                None => [None, None, None],
            },
        }
    }
}

fn apply_question(
    conn: &Connection,
    ticket: &Ticket,
    question: &FoldQuestion,
) -> Result<bool, TicketError> {
    let existing: Option<QuestionCache> = conn
        .query_row(
            "SELECT date, created_n, status, question, answer_date, answer_text, revised_at, \
             asked_by, answered_by, resolved_by, revised_by, context, recommended_option, \
             default_option, blocking, multiple, edited_at, edited_by, clarify_at, \
             clarify_note, clarify_by \
             FROM questions WHERE id = ?1 AND ticket = ?2",
            params![question.id, ticket.id],
            |row| {
                Ok(QuestionCache {
                    date: row.get(0)?,
                    created_n: row.get(1)?,
                    status: row.get(2)?,
                    question: row.get(3)?,
                    answer_date: row.get(4)?,
                    answer_text: row.get(5)?,
                    revised_at: row.get(6)?,
                    actors: [row.get(7)?, row.get(8)?, row.get(9)?, row.get(10)?],
                    context: row.get(11)?,
                    recommended: row.get(12)?,
                    default: row.get(13)?,
                    blocking: row.get::<_, i64>(14)? != 0,
                    multiple: row.get::<_, i64>(15)? != 0,
                    edited_at: row.get(16)?,
                    edited_by: row.get(17)?,
                    clarify: [row.get(18)?, row.get(19)?, row.get(20)?],
                })
            },
        )
        .optional()?;
    if let Some(was) = &question.was {
        record_alias_tx(conn, &ticket.id, was, &question.id)?;
    }
    let want = QuestionCache::of(question);
    let values = params![
        question.id,
        ticket.id,
        want.date,
        want.created_n,
        want.status,
        want.question,
        want.answer_date,
        want.answer_text,
        want.revised_at,
        want.actors[0],
        want.actors[1],
        want.actors[2],
        want.actors[3],
        want.context,
        want.recommended,
        want.default,
        i64::from(want.blocking),
        i64::from(want.multiple),
        want.edited_at,
        want.edited_by,
        want.clarify[0],
        want.clarify[1],
        want.clarify[2]
    ];
    let mut reindex = match existing {
        Some(row) => {
            if row != want {
                conn.execute(
                    "UPDATE questions SET date = ?3, created_n = ?4, status = ?5, question = ?6, \
                     answer_date = ?7, answer_text = ?8, revised_at = ?9, asked_by = ?10, \
                     answered_by = ?11, resolved_by = ?12, revised_by = ?13, context = ?14, \
                     recommended_option = ?15, default_option = ?16, blocking = ?17, \
                     multiple = ?18, edited_at = ?19, edited_by = ?20, clarify_at = ?21, \
                     clarify_note = ?22, clarify_by = ?23 WHERE id = ?1 AND ticket = ?2",
                    values,
                )?;
            }
            row.question != want.question
                || row.answer_text != want.answer_text
                || row.context != want.context
        }
        None => {
            conn.execute(
                "INSERT INTO questions (id, ticket, date, created_n, status, question, \
                 answer_date, answer_text, revised_at, asked_by, answered_by, resolved_by, \
                 revised_by, context, recommended_option, default_option, blocking, multiple, \
                 edited_at, edited_by, clarify_at, clarify_note, clarify_by) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, \
                 ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
                values,
            )?;
            true
        }
    };
    // Upserted in place; a row beyond a shorter list (TCK-sydn: an edit
    // dropped options) is deleted below.
    let mut stmt =
        conn.prepare("SELECT idx, text, detail, approved FROM suggestions WHERE question = ?1")?;
    type StoredSuggestion = (String, Option<String>, bool);
    let stored: HashMap<i64, StoredSuggestion> = stmt
        .query_map(params![question.id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                (
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)? != 0,
                ),
            ))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    for (idx, suggestion) in question.suggestions.iter().enumerate() {
        let idx = idx as i64;
        match stored.get(&idx) {
            Some((text, detail, approved)) => {
                if *text != suggestion.text
                    || *detail != suggestion.detail
                    || *approved != suggestion.approved
                {
                    conn.execute(
                        "UPDATE suggestions SET text = ?1, detail = ?2, approved = ?3 \
                         WHERE question = ?4 AND idx = ?5",
                        params![
                            suggestion.text,
                            suggestion.detail,
                            i64::from(suggestion.approved),
                            question.id,
                            idx
                        ],
                    )?;
                    // The option texts ride the question's index row.
                    reindex |= *text != suggestion.text || *detail != suggestion.detail;
                }
            }
            None => {
                conn.execute(
                    "INSERT INTO suggestions (question, idx, text, detail, approved) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        question.id,
                        idx,
                        suggestion.text,
                        suggestion.detail,
                        i64::from(suggestion.approved)
                    ],
                )?;
                reindex = true;
            }
        }
    }
    let kept = question.suggestions.len() as i64;
    if stored.keys().any(|idx| *idx >= kept) {
        conn.execute(
            "DELETE FROM suggestions WHERE question = ?1 AND idx >= ?2",
            params![question.id, kept],
        )?;
        // The dropped option texts leave the question's index row.
        reindex = true;
    }
    Ok(reindex)
}

/// Record `old → new` for `ticket` (idempotent).
fn record_alias_tx(
    conn: &Connection,
    ticket: &str,
    old: &str,
    new: &str,
) -> Result<(), TicketError> {
    if old == new {
        return Ok(());
    }
    conn.execute(
        "INSERT OR IGNORE INTO discussion_aliases (ticket, old, new) VALUES (?1, ?2, ?3)",
        params![ticket, old, new],
    )?;
    Ok(())
}

// --- backfill ------------------------------------------------------------------------

/// The v13 post-migration hook: the creation-order columns (only when
/// absent — `ADD COLUMN` has no `IF NOT EXISTS`), then backfill every
/// ticket.
pub(super) fn backfill_v13(conn: &Connection) -> Result<(), TicketError> {
    let has_column = |table: &str, column: &str| -> Result<bool, TicketError> {
        Ok(conn.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1)"),
            params![column],
            |row| row.get(0),
        )?)
    };
    if !has_column("comments", "created_at")? {
        conn.execute_batch(
            "ALTER TABLE comments ADD COLUMN created_at TEXT; \
             UPDATE comments SET created_at = date;",
        )?;
    }
    if !has_column("comments", "created_n")? {
        conn.execute_batch(
            "ALTER TABLE comments ADD COLUMN created_n INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    if !has_column("questions", "created_n")? {
        conn.execute_batch(
            "ALTER TABLE questions ADD COLUMN created_n INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    backfill_tx(conn)
}

/// Backfill every ticket that has rows without an `add` event.
pub(super) fn backfill_tx(conn: &Connection) -> Result<(), TicketError> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT ticket FROM comments c WHERE NOT EXISTS (SELECT 1 FROM \
         discussion_events e WHERE e.ticket = c.ticket AND e.entity = c.id AND \
         e.op = 'comment.add') \
         UNION SELECT DISTINCT ticket FROM questions q WHERE NOT EXISTS (SELECT 1 FROM \
         discussion_events e WHERE e.ticket = q.ticket AND e.entity = q.id AND \
         e.op = 'question.add') ORDER BY 1",
    )?;
    let tickets = stmt
        .query_map((), |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for ticket in tickets {
        backfill_ticket_tx(conn, &ticket)?;
    }
    Ok(())
}

/// Backfill one ticket's event-less rows (see the module docs): legacy
/// ids are re-keyed to content-derived ids (alias recorded), the synthetic
/// events inserted, and the creation order columns set from them. Cheap
/// when there is nothing to do (one indexed query). A report comment always
/// has its event, so no row read here has a `doc` (TCK-5mw7; the column does
/// not exist yet when the v13 step runs this).
pub(super) fn backfill_ticket_tx(conn: &Connection, ticket: &str) -> Result<(), TicketError> {
    let mut stmt = conn.prepare(
        "SELECT id, date, target, target_revision, from_lc, to_lc, src_text, text, status, \
         deleted_at FROM comments c WHERE ticket = ?1 AND NOT EXISTS (SELECT 1 FROM \
         discussion_events e WHERE e.ticket = c.ticket AND e.entity = c.id AND \
         e.op = 'comment.add') ORDER BY length(id), id",
    )?;
    let comment_rows = stmt
        .query_map(params![ticket], |row| {
            Ok(LegacyComment {
                id: row.get(0)?,
                legacy: None,
                date: row.get(1)?,
                target: row.get(2)?,
                target_revision: row.get(3)?,
                from_lc: row.get(4)?,
                to_lc: row.get(5)?,
                src_text: row.get(6)?,
                text: row.get(7)?,
                status: row.get(8)?,
                deleted_at: row.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = conn.prepare(
        "SELECT id, date, status, question, answer_date, answer_text, revised_at FROM \
         questions q WHERE ticket = ?1 AND NOT EXISTS (SELECT 1 FROM discussion_events e \
         WHERE e.ticket = q.ticket AND e.entity = q.id AND e.op = 'question.add') \
         ORDER BY length(id), id",
    )?;
    let question_rows = stmt
        .query_map(params![ticket], |row| {
            Ok(LegacyQuestion {
                id: row.get(0)?,
                legacy: None,
                date: row.get(1)?,
                status: row.get(2)?,
                text: row.get(3)?,
                answer_date: row.get(4)?,
                answer_text: row.get(5)?,
                revised_at: row.get(6)?,
                suggestions: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if comment_rows.is_empty() && question_rows.is_empty() {
        return Ok(());
    }
    conn.execute_batch("PRAGMA defer_foreign_keys = ON;")?;
    let count: i64 = conn.query_row(
        "SELECT (SELECT COUNT(*) FROM comments) + (SELECT COUNT(*) FROM questions)",
        (),
        |row| row.get(0),
    )?;
    let len = id_len(count.max(0) as u64);
    let taken = |id: &str| id_taken(conn, id).unwrap_or(true);
    let mut comments = Vec::with_capacity(comment_rows.len());
    for mut row in comment_rows {
        if discussion::is_legacy_id(&row.id) {
            let new = derive_id("c", ticket, &row.id, &row.date, &row.text, len, &taken);
            conn.execute(
                "UPDATE comments SET id = ?1 WHERE id = ?2",
                params![new, row.id],
            )?;
            record_alias_tx(conn, ticket, &row.id, &new)?;
            row.legacy = Some(std::mem::replace(&mut row.id, new));
        }
        comments.push(row);
    }
    let mut questions = Vec::with_capacity(question_rows.len());
    for mut row in question_rows {
        let mut stmt = conn
            .prepare("SELECT text, approved FROM suggestions WHERE question = ?1 ORDER BY idx")?;
        row.suggestions = stmt
            .query_map(params![row.id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if discussion::is_legacy_id(&row.id) {
            let new = derive_id("q", ticket, &row.id, &row.date, &row.text, len, &taken);
            conn.execute(
                "UPDATE questions SET id = ?1 WHERE id = ?2",
                params![new, row.id],
            )?;
            conn.execute(
                "UPDATE suggestions SET question = ?1 WHERE question = ?2",
                params![new, row.id],
            )?;
            record_alias_tx(conn, ticket, &row.id, &new)?;
            row.legacy = Some(std::mem::replace(&mut row.id, new));
        }
        questions.push(row);
    }
    let events = backfill_events(&comments, &questions);
    for event in &events {
        insert_event_tx(conn, ticket, event)?;
    }
    // The creation-order columns come from the add events.
    for event in &events {
        match &event.op {
            Op::CommentAdd { .. } => {
                conn.execute(
                    "UPDATE comments SET created_at = ?1, created_n = ?2 WHERE id = ?3",
                    params![event.at, event.n, event.id],
                )?;
            }
            Op::QuestionAdd { .. } => {
                conn.execute(
                    "UPDATE questions SET created_n = ?1 WHERE id = ?2",
                    params![event.n, event.id],
                )?;
            }
            _ => {}
        }
    }
    Ok(())
}
