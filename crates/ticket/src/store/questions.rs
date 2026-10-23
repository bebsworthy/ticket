//! Question storage (TCK-0015, SPEC §4.3): batch add, listing, and the
//! lifecycle transitions over the schema-v1 `questions`/`suggestions`
//! tables.
//!
//! **ID allocation** follows the TCK-0002/TCK-0004 pattern (the comments
//! module is the direct precedent): the counter read-increment and EVERY
//! question INSERT of the batch run inside **one `BEGIN IMMEDIATE`
//! transaction** — a whole batch allocates its id range with a single
//! `value = value + N … RETURNING`. A rolled-back number was never
//! assigned; the next add takes it (no gap on failure, no reuse of a live
//! id). Ids render as `q-%06d` (`q-000045`, SPEC §4.3's spelling).
//!
//! **Batch atomicity is parse-before-write**: the command layer pre-parses
//! ALL stdin lines and hands this module only fully valid input, so the
//! transaction below never fails on a mid-batch validation — the
//! all-or-nothing guarantee lives upstream (a bad line aborts before any
//! DB write at all).
//!
//! **Suggestion indices are 0-based in storage** (`suggestions.idx`, the
//! DDL's positional key) and **1-based on the CLI** (`approve
//! --suggestion N`, the flag's frozen help text) — this module takes the
//! 1-based number and converts at the edge, erroring with the human range.
//!
//! **Invariance (this ticket's spec, MUST hold):** every question op —
//! add, answer, approve, resolve, reopen — bumps the ticket's `modified_at`
//! (strictly monotonic, the TCK-0004 rule) and touches NOTHING else on the
//! ticket row: `desc_hash`/`spec_hash`/`revision` are never recomputed or
//! rewritten (revision excludes questions, TCK-0005), and no mirror file
//! other than `questions.md` is ever written (the command layer's
//! questions-only regeneration seam). Soft-deleted tickets refuse question
//! mutations (restore first); `list` works on them. Questions have no
//! soft-delete of their own (the schema has no `deleted_at` on questions).
//! `resolve` is final for `answer`/`approve`; `reopen` (TCK-0106) is the one
//! way back, stamping `revised_at` and clearing every approval.

use std::collections::HashMap;

use rusqlite::{params, Connection, Row};

use crate::clock::{monotonic_after, now_utc};
use crate::error::{ErrorKind, TicketError};
use crate::model::{Question, Suggestion};

use super::comments::bump_modified_at;
use super::tickets::{deleted_mutation_error, finish_tx, require_ticket};
use super::Store;

/// `question list` filters (None = no filter).
#[derive(Debug, Clone, Copy, Default)]
pub struct QuestionFilter {
    /// Only questions in this status (`"open"` | `"answered"` |
    /// `"resolved"`); `None` = every status.
    pub status: Option<&'static str>,
}

/// One parsed batch line (already validated by the command layer): the
/// question text plus its optional suggestion texts, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewQuestion {
    pub question: String,
    /// Suggestion texts, stored at `idx` 0..n in this order.
    pub suggestions: Vec<String>,
}

/// A question joined with its suggestions (SPEC §4.3's view shape) — what
/// every render and JSON payload consumes. Suggestions are `idx`-ascending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionView {
    pub question: Question,
    pub suggestions: Vec<Suggestion>,
}

/// One project-inbox row (TCK-0027): a [`QuestionView`] joined with its
/// ticket's CURRENT title and soft-delete state — `GET /api/questions`'s
/// server-side join (the deletion flag rides the row so the inbox can
/// mark questions whose ticket is soft-deleted; they stay listed for
/// parity with the ticket-scoped list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectQuestion {
    pub view: QuestionView,
    pub title: String,
    /// The owning ticket's soft-delete state (`deleted_at IS NOT NULL`).
    pub ticket_deleted: bool,
    /// TCK-0100: the owning ticket's status and theme slug (the inbox row
    /// shows both beside the ticket link).
    pub ticket_status: String,
    pub ticket_theme: Option<String>,
}

/// `q-%06d` — six zero-padded digits (SPEC §4.3's `q-000045`; padding is a
/// render concern, the counter stays a plain number).
pub fn format_question_id(num: i64) -> String {
    format!("q-{:0>6}", num)
}

impl Store {
    /// Insert a (pre-validated) batch of questions in ONE `BEGIN IMMEDIATE`
    /// transaction: the id range allocation, every question row, every
    /// suggestion row, and the `modified_at` bump commit together or not at
    /// all. Returns the stored rows in insertion order (the command layer
    /// renders the inserted table from them).
    pub fn add_questions(
        &self,
        ticket_id: &str,
        batch: &[NewQuestion],
    ) -> Result<Vec<QuestionView>, TicketError> {
        debug_assert!(!batch.is_empty(), "the command layer refuses empty batches");
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            // TCK-0002/TCK-0004 allocation pattern, batch form: ensure-seed,
            // then one read-increment of the WHOLE range via RETURNING — all
            // inside this one transaction.
            conn.execute(
                "INSERT INTO counters(name, value) VALUES ('question', 0) \
                 ON CONFLICT DO NOTHING",
                (),
            )?;
            let count = batch.len() as i64;
            let last: i64 = conn.query_row(
                "UPDATE counters SET value = value + ?1 WHERE name = 'question' \
                 RETURNING value",
                params![count],
                |row| row.get(0),
            )?;
            let ids: Vec<String> = ((last - count + 1)..=last)
                .map(format_question_id)
                .collect();
            for id in &ids {
                let exists: bool = conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM questions WHERE id = ?1)",
                    params![id],
                    |row| row.get(0),
                )?;
                if exists {
                    return Err(TicketError::new(
                        ErrorKind::Conflict,
                        format!(
                            "question id {id} already exists (the question counter is behind \
                             the data — never reuse ids; fix the counters table manually)"
                        ),
                    ));
                }
            }
            let now = now_utc();
            for (input, id) in batch.iter().zip(&ids) {
                conn.execute(
                    "INSERT INTO questions (id, ticket, date, status, question, answer_date, \
                     answer_text) VALUES (?1, ?2, ?3, 'open', ?4, NULL, NULL)",
                    params![id, ticket_id, now, input.question],
                )?;
                for (idx, text) in input.suggestions.iter().enumerate() {
                    conn.execute(
                        "INSERT INTO suggestions (question, idx, text, approved) \
                         VALUES (?1, ?2, ?3, 0)",
                        params![id, idx as i64, text],
                    )?;
                }
            }
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            // TCK-0016: the whole batch's question texts enter the index in
            // this same transaction (one reindex covers all inserted rows).
            super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
            let mut views = Vec::with_capacity(batch.len());
            for id in &ids {
                views.push(require_question(conn, ticket_id, id)?);
            }
            Ok(views)
        })();
        finish_tx(conn, result)
    }

    /// List a ticket's questions (id-ascending), optionally filtered by
    /// status, each joined with its suggestions.
    pub fn list_questions(
        &self,
        ticket_id: &str,
        filter: &QuestionFilter,
    ) -> Result<Vec<QuestionView>, TicketError> {
        let conn = &self.conn;
        let mut questions: Vec<Question> = match filter.status {
            Some(status) => {
                let mut stmt = conn.prepare(
                    "SELECT id, ticket, date, status, question, answer_date, answer_text, revised_at \
                     FROM questions WHERE ticket = ?1 AND status = ?2 ORDER BY id",
                )?;
                let rows = stmt
                    .query_map(params![ticket_id, status], map_question)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            }
            None => {
                let mut stmt = conn.prepare(
                    "SELECT id, ticket, date, status, question, answer_date, answer_text, revised_at \
                     FROM questions WHERE ticket = ?1 ORDER BY id",
                )?;
                let rows = stmt
                    .query_map(params![ticket_id], map_question)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            }
        };
        if questions.is_empty() {
            return Ok(Vec::new());
        }
        let mut by_question = suggestions_by_question(conn, &questions)?;
        Ok(questions
            .drain(..)
            .map(|question| {
                let suggestions = by_question.remove(&question.id).unwrap_or_default();
                QuestionView {
                    question,
                    suggestions,
                }
            })
            .collect())
    }

    /// List questions across EVERY ticket (the project-wide inbox mode,
    /// TCK-0027's `GET /api/questions`): optionally filtered to a status
    /// set (empty slice = every status), `id`-ascending — id allocation is
    /// monotonic, so id order is age order (the inbox's oldest-first) —
    /// each row joined with its ticket's CURRENT title. Like the
    /// ticket-scoped `list`, soft-deleted tickets are not hidden: their
    /// questions stay listed (mutations refuse until restore).
    pub fn list_questions_project(
        &self,
        statuses: &[&'static str],
    ) -> Result<Vec<ProjectQuestion>, TicketError> {
        let conn = &self.conn;
        let base = "SELECT q.id, q.ticket, q.date, q.status, q.question, q.answer_date, \
                    q.answer_text, q.revised_at, t.title, CASE WHEN t.deleted_at IS NULL THEN 0 ELSE 1 END, \
                    t.status AS ticket_status, t.theme AS ticket_theme \
                    FROM questions q JOIN tickets t ON t.id = q.ticket";
        let mut rows: Vec<ProjectRowParts> = if statuses.is_empty() {
            let mut stmt = conn.prepare(&format!("{base} ORDER BY q.id"))?;
            let rows = stmt
                .query_map((), map_question_with_title)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        } else {
            let placeholders = std::iter::repeat_n("?", statuses.len())
                .collect::<Vec<_>>()
                .join(", ");
            let mut stmt = conn.prepare(&format!(
                "{base} WHERE q.status IN ({placeholders}) ORDER BY q.id"
            ))?;
            let rows = stmt
                .query_map(
                    rusqlite::params_from_iter(statuses),
                    map_question_with_title,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let questions: Vec<Question> = rows.iter().map(|parts| &parts.question).cloned().collect();
        let mut by_question = suggestions_by_question(conn, &questions)?;
        Ok(rows
            .drain(..)
            .map(|parts| {
                let suggestions = by_question.remove(&parts.question.id).unwrap_or_default();
                ProjectQuestion {
                    view: QuestionView {
                        question: parts.question,
                        suggestions,
                    },
                    title: parts.title,
                    ticket_deleted: parts.ticket_deleted,
                    ticket_status: parts.ticket_status,
                    ticket_theme: parts.ticket_theme,
                }
            })
            .collect())
    }

    /// `question approve <qid> --suggestion N`: set `approved=1` on the
    /// N-th suggestion (1-based, the CLI spelling) and move the question to
    /// `answered`. A second approval on ANOTHER suggestion is legal
    /// (multi-select); re-approving the same one is Invalid (idempotent-error
    /// semantics, the restore rule). Bumps the ticket's `modified_at` only.
    pub fn approve_suggestion(
        &self,
        ticket_id: &str,
        qid: &str,
        suggestion: usize,
    ) -> Result<QuestionView, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            let view = require_question(conn, ticket_id, qid)?;
            if view.question.status == "resolved" {
                return Err(resolved_terminal_error(qid, "approve a suggestion of"));
            }
            let len = view.suggestions.len();
            if len == 0 {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "--suggestion {suggestion}: question {qid} has no suggestions — answer \
                         it instead (`ticket task {ticket_id} question answer {qid} --text …`)"
                    ),
                ));
            }
            if suggestion < 1 || suggestion > len {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "--suggestion {suggestion}: out of range — question {qid} has {len} \
                         suggestion{} (valid: 1..={len})",
                        if len == 1 { "" } else { "s" }
                    ),
                )
                .with_details(serde_json::json!({
                    "suggestion": suggestion,
                    "valid": [1, len],
                })));
            }
            let picked = &view.suggestions[suggestion - 1];
            if picked.approved {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "suggestion {suggestion} of question {qid} is already approved \
                         (multi-select is legal — pick another, 1..={len})"
                    ),
                ));
            }
            conn.execute(
                "UPDATE suggestions SET approved = 1 WHERE question = ?1 AND idx = ?2",
                params![qid, picked.idx],
            )?;
            conn.execute(
                "UPDATE questions SET status = 'answered' WHERE id = ?1",
                params![qid],
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            // TCK-0016: approve only flips flags/status — no searchable text
            // changes (suggestions are not in the index), so no reindex.
            // Logged decision.
            require_question(conn, ticket_id, qid)
        })();
        finish_tx(conn, result)
    }

    /// `question answer <qid>`: write `answer={date, text}` and move the
    /// question to `answered`. Overwrites a previous answer (the single
    /// answer slot is the schema's; the old text is accepted as lost v1).
    /// The answer date is strictly monotonic against the question's dates.
    /// Bumps the ticket's `modified_at` only.
    pub fn answer_question(
        &self,
        ticket_id: &str,
        qid: &str,
        text: &str,
    ) -> Result<QuestionView, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            let view = require_question(conn, ticket_id, qid)?;
            if view.question.status == "resolved" {
                return Err(resolved_terminal_error(qid, "answer"));
            }
            let date = monotonic_after(latest_question_date(&view), &now_utc());
            conn.execute(
                "UPDATE questions SET answer_date = ?1, answer_text = ?2, status = 'answered' \
                 WHERE id = ?3",
                params![date, text, qid],
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            // TCK-0016: the answer text is searchable (it rides the
            // question's single index row).
            super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
            require_question(conn, ticket_id, qid)
        })();
        finish_tx(conn, result)
    }

    /// `question resolve <qid>`: `answered` → `resolved` (the agent
    /// confirms it acted on the answer). On `open` → Invalid WITH the
    /// explanation the acceptance demands ("answer or approve first");
    /// on `resolved` → Invalid (idempotent-error). Bumps the ticket's
    /// `modified_at` only.
    pub fn resolve_question(
        &self,
        ticket_id: &str,
        qid: &str,
    ) -> Result<QuestionView, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            let view = require_question(conn, ticket_id, qid)?;
            match view.question.status.as_str() {
                "open" => Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "question {qid} is open — answer or approve first \
                         (`ticket task {ticket_id} question answer {qid} --text …`, or \
                         `question approve {qid} --suggestion N`)"
                    ),
                )),
                "resolved" => Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!("question {qid} is already resolved"),
                )),
                _ => {
                    conn.execute(
                        "UPDATE questions SET status = 'resolved' WHERE id = ?1",
                        params![qid],
                    )?;
                    bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
                    // TCK-0016: resolve changes no searchable text — no
                    // reindex. Logged decision.
                    require_question(conn, ticket_id, qid)
                }
            }
        })();
        finish_tx(conn, result)
    }
    /// `question reopen <qid>` (TCK-0106): `resolved` → `answered`, the way
    /// back when the owner reverses a decision the agent already acted on.
    /// Every approval is cleared and the answer text is kept, so the new
    /// decision is whatever is approved/answered next; a question left with
    /// neither lands in `open` (status stays derivable). Stamps
    /// `revised_at` (strictly after every date the question carries). On
    /// `open`/`answered` → Invalid (idempotent-error, the `resolve` rule).
    /// Bumps the ticket's `modified_at` only.
    pub fn reopen_question(&self, ticket_id: &str, qid: &str) -> Result<QuestionView, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            let view = require_question(conn, ticket_id, qid)?;
            if view.question.status != "resolved" {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "question {qid} is {} — only a resolved question can be reopened \
                         (change its decision with `ticket task {ticket_id} question answer \
                         {qid} --text …` or `question approve {qid} --suggestion N`)",
                        view.question.status
                    ),
                ));
            }
            let status = if view.question.answer_text.is_some() {
                "answered"
            } else {
                "open"
            };
            let revised = monotonic_after(latest_question_date(&view), &now_utc());
            conn.execute(
                "UPDATE suggestions SET approved = 0 WHERE question = ?1",
                params![qid],
            )?;
            conn.execute(
                "UPDATE questions SET status = ?1, revised_at = ?2 WHERE id = ?3",
                params![status, revised, qid],
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            // Reopen changes no searchable text (the answer stays; suggestions
            // are not indexed) — no reindex, the resolve rule.
            require_question(conn, ticket_id, qid)
        })();
        finish_tx(conn, result)
    }
}

/// The latest date a question carries — its creation, answer, or last
/// reopen — the anchor the next answer/reopen date must strictly follow.
fn latest_question_date(view: &QuestionView) -> &str {
    let question = &view.question;
    [
        question.answer_date.as_deref(),
        question.revised_at.as_deref(),
    ]
    .into_iter()
    .flatten()
    .fold(question.date.as_str(), |latest, date| latest.max(date))
}

/// Fetch one question (with suggestions) scoped to its ticket, mapping
/// absence to NotFound.
fn require_question(
    conn: &Connection,
    ticket_id: &str,
    qid: &str,
) -> Result<QuestionView, TicketError> {
    let question = conn
        .query_row(
            "SELECT id, ticket, date, status, question, answer_date, answer_text, revised_at \
             FROM questions WHERE ticket = ?1 AND id = ?2",
            params![ticket_id, qid],
            map_question,
        )
        .map_err(|err| match err {
            rusqlite::Error::QueryReturnedNoRows => TicketError::new(
                ErrorKind::NotFound,
                format!(
                    "question {qid} not found on ticket {ticket_id} — run `ticket task \
                     {ticket_id} question list`"
                ),
            ),
            other => other.into(),
        })?;
    let mut stmt = conn.prepare(
        "SELECT question, idx, text, approved FROM suggestions WHERE question = ?1 ORDER BY idx",
    )?;
    let suggestions = stmt
        .query_map(params![qid], map_suggestion)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(QuestionView {
        question,
        suggestions,
    })
}

/// Suggestions of `questions`, grouped by question id, `idx`-ascending —
/// the join half of every view.
fn suggestions_by_question(
    conn: &Connection,
    questions: &[Question],
) -> Result<HashMap<String, Vec<Suggestion>>, TicketError> {
    let ids: Vec<&str> = questions.iter().map(|q| q.id.as_str()).collect();
    let placeholders = std::iter::repeat_n("?", ids.len())
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT question, idx, text, approved FROM suggestions \
         WHERE question IN ({placeholders}) ORDER BY question, idx"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut grouped: HashMap<String, Vec<Suggestion>> = HashMap::new();
    let rows = stmt
        .query_map(rusqlite::params_from_iter(ids.iter()), map_suggestion)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for suggestion in rows {
        grouped
            .entry(suggestion.question.clone())
            .or_default()
            .push(suggestion);
    }
    Ok(grouped)
}

/// Map a `questions` row onto [`Question`] (column names are looked up, so
/// the mapping fails loudly if the SELECT and the struct drift apart).
fn map_question(row: &Row<'_>) -> rusqlite::Result<Question> {
    Ok(Question {
        id: row.get("id")?,
        ticket: row.get("ticket")?,
        date: row.get("date")?,
        status: row.get("status")?,
        question: row.get("question")?,
        answer_date: row.get("answer_date")?,
        answer_text: row.get("answer_text")?,
        revised_at: row.get("revised_at")?,
    })
}

/// One project-inbox SELECT row before its suggestions are attached.
struct ProjectRowParts {
    question: Question,
    title: String,
    ticket_deleted: bool,
    ticket_status: String,
    ticket_theme: Option<String>,
}

/// [`map_question`] plus the joined ticket title, soft-delete flag, and
/// (TCK-0100) status + theme — the project-wide list's SELECT shape; the
/// flag is an expression, so it is read positionally (column 9).
fn map_question_with_title(row: &Row<'_>) -> rusqlite::Result<ProjectRowParts> {
    Ok(ProjectRowParts {
        question: map_question(row)?,
        title: row.get("title")?,
        ticket_deleted: row.get::<_, i64>(9)? != 0,
        ticket_status: row.get("ticket_status")?,
        ticket_theme: row.get("ticket_theme")?,
    })
}

/// Map a `suggestions` row onto [`Suggestion`].
fn map_suggestion(row: &Row<'_>) -> rusqlite::Result<Suggestion> {
    Ok(Suggestion {
        question: row.get("question")?,
        idx: row.get("idx")?,
        text: row.get("text")?,
        approved: row.get::<_, i64>("approved")? != 0,
    })
}

/// "Cannot touch a resolved question" — `answer`/`approve` refuse it;
/// `reopen` (TCK-0106) is the way back.
fn resolved_terminal_error(qid: &str, verb: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "question {qid} is resolved — reopen it first to {verb} it \
             (`question reopen {qid}` changes the decision of record)"
        ),
    )
}
