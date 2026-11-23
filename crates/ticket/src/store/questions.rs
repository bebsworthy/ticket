//! Question storage (TCK-0015, SPEC §4.3): batch add, listing, and the
//! lifecycle transitions over the schema-v1 `questions`/`suggestions`
//! tables.
//!
//! **The log is the source of truth (TCK-0131)**, as for comments: every
//! op appends its event(s) to the ticket's discussion log and re-applies
//! the fold inside the same `BEGIN IMMEDIATE` (`store/discussion.rs`). Ids
//! are random (`q-7k2m9xq`), drawn inside the transaction; a legacy
//! `q-000045` resolves through `discussion_aliases`. A batch's events share
//! one stamp with consecutive `n`, so the batch order survives; rows order
//! by `(date, created_n, id)`. `resolve` records the eid of the last
//! decision it saw (`basis`) — the fold ignores a resolve that missed a
//! later decision from another clone.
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
//! way back, stamping `revised_at` and clearing every approval. `edit`
//! (TCK-sydn) rewords an open or answered question in place. TCK-6cbv:
//! until resolve the decision changes in place (`approve` replaces on a
//! single-choice question, `unapprove`, `unanswer`), and `clarify` /
//! `unclarify` flag an open question for the agent — single-event ops
//! sharing [`Store::question_op`]'s transaction shape.

use std::collections::HashMap;

use rusqlite::{params, Connection, Row};

use crate::clock::{monotonic_after, now_utc};
use crate::error::{ErrorKind, TicketError};
use crate::model::{Asset, Question, Suggestion};

use crate::discussion::{Op, OptionBody, QuestionBody};

use super::assets::{add_asset_tx, require_asset, NewAsset};
use super::comments::bump_modified_at;
use super::discussion::{
    append_batch_tx, append_local_tx, backfill_ticket_tx, draw_id_tx, fold_tx, resolve_id_tx,
};
use super::parents::OPEN_LANE_ORDER;
use super::tickets::{deleted_mutation_error, require_ticket};
use super::Store;

/// `question list` filters (None = no filter).
#[derive(Debug, Clone, Copy, Default)]
pub struct QuestionFilter {
    /// Only questions in this status (`"open"` | `"answered"` |
    /// `"resolved"`); `None` = every status.
    pub status: Option<&'static str>,
}

/// One parsed batch line (already validated by the command layer): the
/// question's body (TCK-97av), suggestions stored at `idx` 0..n in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewQuestion {
    pub body: QuestionBody,
}

impl NewQuestion {
    /// A question with only its text and option titles.
    pub fn plain(question: &str, suggestions: &[&str]) -> NewQuestion {
        NewQuestion {
            body: QuestionBody::plain(
                question.to_string(),
                suggestions.iter().map(|text| text.to_string()).collect(),
            ),
        }
    }
}

/// One image `question add` uploads (TCK-vhsa): the asset row's input,
/// the mirror path its bytes were written to (`<dir>/assets/<file>`,
/// project-relative), and the write's timestamp (row `created_at` and the
/// `mirror_state` generation time).
#[derive(Debug, Clone)]
pub struct NewAssetFile {
    pub asset: NewAsset,
    pub mirror_path: String,
    pub generated_at: String,
}

/// What [`Store::edit_question_with_assets`] did (TCK-sydn): the asset
/// rows of the images the edit uploaded, the edited question, and whether
/// the edit cleared approvals (the options or `multiple` changed under at
/// least one approval — the CLI's advisory).
#[derive(Debug, Clone)]
pub struct EditedQuestion {
    pub assets: Vec<Asset>,
    pub view: QuestionView,
    pub approvals_cleared: bool,
}

/// A question joined with its suggestions (SPEC §4.3's view shape) — what
/// every render and JSON payload consumes. Suggestions are `idx`-ascending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionView {
    pub question: Question,
    pub suggestions: Vec<Suggestion>,
}

/// A project's numbers in the cross-project inbox (TCK-st5d).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InboxCounts {
    /// Live tickets in an open status.
    pub open: i64,
    /// Those in `doing`.
    pub doing: i64,
    /// Open questions not handed back to the agent for clarification.
    pub to_decide: i64,
}

/// One project-inbox row (TCK-0027): a [`QuestionView`] joined with its
/// ticket's CURRENT title and soft-delete state — the server-side join of
/// `GET /api/projects/{code}/questions` (the deletion flag rides the row so the inbox can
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
    /// TCK-7v8m: the owning ticket's description (the inbox card's
    /// `ticket_excerpt` derives from it; the full text stays on `task show`).
    pub description: String,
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
        Ok(self.add_questions_with_assets(ticket_id, &[], batch)?.1)
    }

    /// [`Store::add_questions`] plus the asset rows of the images the batch
    /// uploads (TCK-vhsa), in ONE `BEGIN IMMEDIATE`: each asset row and its
    /// file's `mirror_state` record (the caller has ALREADY written the
    /// bytes, file-first like `asset add`), then the questions. The fold
    /// apply's reindex covers the asset rows too — one FTS pass. A failure
    /// rolls everything back; the caller then deletes the files it wrote.
    pub fn add_questions_with_assets(
        &self,
        ticket_id: &str,
        assets: &[NewAssetFile],
        batch: &[NewQuestion],
    ) -> Result<(Vec<Asset>, Vec<QuestionView>), TicketError> {
        debug_assert!(!batch.is_empty(), "the command layer refuses empty batches");
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            let mut created = Vec::with_capacity(assets.len());
            for file in assets {
                let id = add_asset_tx(conn, ticket_id, &file.asset, &file.generated_at)?;
                self.mirror_record(
                    &file.mirror_path,
                    &file.asset.sha256,
                    &file.generated_at,
                    &ticket.revision,
                )?;
                created.push(id);
            }
            // TCK-0131: random ids drawn inside this transaction, then the
            // batch's `question.add` events (one stamp, consecutive `n`)
            // whose fold inserts the rows.
            backfill_ticket_tx(conn, ticket_id)?;
            let mut ids: Vec<String> = Vec::with_capacity(batch.len());
            while ids.len() < batch.len() {
                let id = draw_id_tx(conn, "q", &|| self.draw_discussion_bits())?;
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            let now = now_utc();
            let ops = batch
                .iter()
                .zip(&ids)
                .map(|(input, id)| {
                    (
                        id.clone(),
                        Op::QuestionAdd {
                            body: input.body.clone(),
                            was: None,
                        },
                    )
                })
                .collect();
            append_batch_tx(conn, &ticket, "", self.actor().as_deref(), ops)?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            // TCK-0016: the whole batch's question texts entered the index
            // in this same transaction (the fold apply reindexed).
            let mut views = Vec::with_capacity(batch.len());
            for id in &ids {
                views.push(require_question(conn, ticket_id, id)?);
            }
            let mut rows = Vec::with_capacity(created.len());
            for id in &created {
                rows.push(require_asset(conn, ticket_id, id)?);
            }
            Ok((rows, views))
        })();
        self.finish_tx(result)
    }

    /// `question edit <qid>` (TCK-sydn): replace the whole body of an open
    /// or answered question, plus the asset rows of the images the edit
    /// uploads (the caller has ALREADY written their bytes — the add rule),
    /// in ONE `BEGIN IMMEDIATE`. `resolved` → Invalid (reopen first); a
    /// body equal to the current one → Invalid, nothing written. The
    /// `question.edit` event's fold keeps the approvals when the options
    /// (title and detail) and `multiple` are unchanged, else clears them
    /// (status by the reopen rule). The edit date is strictly after every
    /// date the question carries. Bumps the ticket's `modified_at` only;
    /// the fold apply re-indexes when searchable text changed.
    pub fn edit_question_with_assets(
        &self,
        ticket_id: &str,
        assets: &[NewAssetFile],
        qid: &str,
        body: &QuestionBody,
    ) -> Result<EditedQuestion, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            backfill_ticket_tx(conn, ticket_id)?;
            let qid = &resolve_id_tx(conn, ticket_id, qid, "questions")?;
            let before = require_question(conn, ticket_id, qid)?;
            if before.question.status == "resolved" {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "question {qid} is resolved — reopen it first (`ticket task {ticket_id} \
                         question reopen {qid}`)"
                    ),
                ));
            }
            if body_of(&before) == *body {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!("question {qid} unchanged"),
                ));
            }
            let mut created = Vec::with_capacity(assets.len());
            for file in assets {
                let id = add_asset_tx(conn, ticket_id, &file.asset, &file.generated_at)?;
                self.mirror_record(
                    &file.mirror_path,
                    &file.asset.sha256,
                    &file.generated_at,
                    &ticket.revision,
                )?;
                created.push(id);
            }
            let floor = monotonic_after(latest_question_date(&before), &now_utc());
            append_local_tx(
                conn,
                &ticket,
                qid,
                &floor,
                self.actor().as_deref(),
                Op::QuestionEdit { body: body.clone() },
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            let view = require_question(conn, ticket_id, qid)?;
            let approvals_cleared = before.suggestions.iter().any(|s| s.approved)
                && !view.suggestions.iter().any(|s| s.approved);
            let mut rows = Vec::with_capacity(created.len());
            for id in &created {
                rows.push(require_asset(conn, ticket_id, id)?);
            }
            Ok(EditedQuestion {
                assets: rows,
                view,
                approvals_cleared,
            })
        })();
        self.finish_tx(result)
    }

    /// List a ticket's questions (creation order: `date, created_n, id`),
    /// optionally filtered by
    /// status, each joined with its suggestions.
    pub fn list_questions(
        &self,
        ticket_id: &str,
        filter: &QuestionFilter,
    ) -> Result<Vec<QuestionView>, TicketError> {
        let conn = &self.conn;
        let mut questions: Vec<Question> = match filter.status {
            Some(status) => {
                let mut stmt = conn.prepare(&format!(
                    "SELECT id, ticket, date, status, question, answer_date, answer_text, revised_at, \
                     asked_by, answered_by, resolved_by, revised_by, \
                     context, recommended_option, default_option, blocking, multiple, edited_at, edited_by, clarify_at, clarify_note, clarify_by, \
                     (SELECT old FROM discussion_aliases a WHERE a.ticket = q.ticket AND a.new = q.id) AS was, {DECIDED_AT_SQL} \
                     FROM questions q WHERE ticket = ?1 AND status = ?2 ORDER BY date, created_n, id"
                ))?;
                let rows = stmt
                    .query_map(params![ticket_id, status], map_question)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            }
            None => {
                let mut stmt = conn.prepare(&format!(
                    "SELECT id, ticket, date, status, question, answer_date, answer_text, revised_at, \
                     asked_by, answered_by, resolved_by, revised_by, \
                     context, recommended_option, default_option, blocking, multiple, edited_at, edited_by, clarify_at, clarify_note, clarify_by, \
                     (SELECT old FROM discussion_aliases a WHERE a.ticket = q.ticket AND a.new = q.id) AS was, {DECIDED_AT_SQL} \
                     FROM questions q WHERE ticket = ?1 ORDER BY date, created_n, id"
                ))?;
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

    /// One project's part of the cross-project inbox (TCK-st5d): its counts
    /// and its [`Store::list_questions_project`] rows, from one snapshot.
    pub fn inbox_snapshot(
        &self,
        statuses: &[&'static str],
    ) -> Result<(InboxCounts, Vec<ProjectQuestion>), TicketError> {
        let tx = self.conn.unchecked_transaction()?;
        let lanes = std::iter::repeat_n("?", OPEN_LANE_ORDER.len())
            .collect::<Vec<_>>()
            .join(", ");
        let (open, doing) = tx.query_row(
            &format!(
                "SELECT COUNT(*), COALESCE(SUM(status = 'doing'), 0) FROM tickets \
                 WHERE deleted_at IS NULL AND status IN ({lanes})"
            ),
            rusqlite::params_from_iter(OPEN_LANE_ORDER),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let to_decide = tx.query_row(
            "SELECT COUNT(*) FROM questions WHERE status = 'open' AND clarify_at IS NULL",
            (),
            |row| row.get(0),
        )?;
        let rows = self.list_questions_project(statuses)?;
        tx.finish()?;
        Ok((
            InboxCounts {
                open,
                doing,
                to_decide,
            },
            rows,
        ))
    }

    /// List questions across EVERY ticket (the project-wide inbox mode,
    /// TCK-0027's `GET /api/projects/{code}/questions`): optionally filtered to a status
    /// set (empty slice = every status), oldest first (`date`, then the
    /// local insertion order — TCK-0131: ids are random, and `created_n`
    /// only orders within one ticket's log) —
    /// each row joined with its ticket's CURRENT title. Like the
    /// ticket-scoped `list`, soft-deleted tickets are not hidden: their
    /// questions stay listed (mutations refuse until restore).
    pub fn list_questions_project(
        &self,
        statuses: &[&'static str],
    ) -> Result<Vec<ProjectQuestion>, TicketError> {
        let conn = &self.conn;
        let base = format!(
            "SELECT q.id, q.ticket, q.date, q.status, q.question, q.answer_date, \
                    q.answer_text, q.revised_at, t.title, CASE WHEN t.deleted_at IS NULL THEN 0 ELSE 1 END, \
                    t.status AS ticket_status, t.theme AS ticket_theme, \
                    t.description AS ticket_description, \
                    (SELECT old FROM discussion_aliases a WHERE a.ticket = q.ticket AND a.new = q.id) AS was, \
                    q.asked_by, q.answered_by, q.resolved_by, q.revised_by, \
                    q.context, q.recommended_option, q.default_option, q.blocking, q.multiple, \
                    q.edited_at, q.edited_by, q.clarify_at, q.clarify_note, q.clarify_by, \
                    {DECIDED_AT_SQL} \
                    FROM questions q JOIN tickets t ON t.id = q.ticket"
        );
        let mut rows: Vec<ProjectRowParts> = if statuses.is_empty() {
            let mut stmt = conn.prepare(&format!("{base} ORDER BY q.date, q.rowid"))?;
            let rows = stmt
                .query_map((), map_question_with_title)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        } else {
            let placeholders = std::iter::repeat_n("?", statuses.len())
                .collect::<Vec<_>>()
                .join(", ");
            let mut stmt = conn.prepare(&format!(
                "{base} WHERE q.status IN ({placeholders}) ORDER BY q.date, q.rowid"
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
                    description: parts.description,
                }
            })
            .collect())
    }

    /// TCK-6cbv: every standing clarify request in the project — `(ticket,
    /// question id)` of the open, flagged questions of live tickets, oldest
    /// request first (`next` lists them as the agent's first job).
    pub fn clarify_requests(&self) -> Result<Vec<(String, String)>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT q.ticket, q.id FROM questions q JOIN tickets t ON t.id = q.ticket \
             WHERE q.status = 'open' AND q.clarify_at IS NOT NULL AND t.deleted_at IS NULL \
             ORDER BY q.clarify_at, q.ticket, q.id",
        )?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// `question approve <qid> --suggestion N`: approve the N-th
    /// suggestion (1-based, the CLI spelling) and move the question to
    /// `answered`. TCK-6cbv: on a single-choice question (`multiple`
    /// false) the approval REPLACES the earlier one (`replace: true` on the
    /// line); on a `multiple` question it adds. Re-approving what is
    /// already the decision is Invalid (idempotent-error semantics, the
    /// restore rule). Clears the clarify flag (the fold). Bumps the
    /// ticket's `modified_at` only.
    pub fn approve_suggestion(
        &self,
        ticket_id: &str,
        qid: &str,
        suggestion: usize,
    ) -> Result<QuestionView, TicketError> {
        self.question_op(ticket_id, qid, |qid, view| {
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
            check_range(qid, suggestion, len)?;
            let picked = &view.suggestions[suggestion - 1];
            let replace = !view.question.multiple;
            if replace {
                // Single choice: already the one approval.
                if view
                    .suggestions
                    .iter()
                    .all(|s| s.approved == (s.idx == picked.idx))
                {
                    return Err(TicketError::new(
                        ErrorKind::Invalid,
                        format!(
                            "option {suggestion} of question {qid} is already approved \
                             (single choice — approving another option switches to it)"
                        ),
                    ));
                }
            } else if picked.approved {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "option {suggestion} of question {qid} is already approved (multiple \
                         choice — `question unapprove {qid} {suggestion}` removes it)"
                    ),
                ));
            }
            Ok((
                String::new(),
                Op::QuestionApprove {
                    suggestion: picked.idx + 1,
                    replace,
                },
            ))
        })
    }

    /// `question unapprove <qid> [N]` (TCK-6cbv): withdraw approval N, or
    /// every approval when `None`; the status is recomputed by the fold
    /// (`answered` while an approval or the answer remains, else `open`)
    /// and the unapprove is the new last decision. `resolved` → Invalid
    /// (reopen first — the TCK-0106 rule stays the one way out); N out of
    /// range, N not approved, or nothing approved → Invalid. Bumps the
    /// ticket's `modified_at` only.
    pub fn unapprove_suggestion(
        &self,
        ticket_id: &str,
        qid: &str,
        suggestion: Option<usize>,
    ) -> Result<QuestionView, TicketError> {
        self.question_op(ticket_id, qid, |qid, view| {
            if view.question.status == "resolved" {
                return Err(resolved_terminal_error(qid, "unapprove"));
            }
            let suggestion = match suggestion {
                Some(n) => {
                    check_range(qid, n, view.suggestions.len())?;
                    if !view.suggestions[n - 1].approved {
                        return Err(TicketError::new(
                            ErrorKind::Invalid,
                            format!("option {n} of question {qid} is not approved"),
                        ));
                    }
                    Some(view.suggestions[n - 1].idx + 1)
                }
                None => {
                    if !view.suggestions.iter().any(|s| s.approved) {
                        return Err(TicketError::new(
                            ErrorKind::Invalid,
                            format!("question {qid} has nothing to unapprove"),
                        ));
                    }
                    None
                }
            };
            Ok((String::new(), Op::QuestionUnapprove { suggestion }))
        })
    }

    /// `question unanswer <qid>` (TCK-6cbv): clear the free answer (text
    /// and date); the status is recomputed like
    /// [`Store::unapprove_suggestion`]'s. `resolved` → Invalid (reopen
    /// first); no answer → Invalid. Bumps the ticket's `modified_at` only;
    /// the fold apply re-indexes (the answer text leaves the index).
    pub fn unanswer_question(
        &self,
        ticket_id: &str,
        qid: &str,
    ) -> Result<QuestionView, TicketError> {
        self.question_op(ticket_id, qid, |qid, view| {
            if view.question.status == "resolved" {
                return Err(resolved_terminal_error(qid, "unanswer"));
            }
            if view.question.answer_text.is_none() {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!("question {qid} has no answer to clear"),
                ));
            }
            Ok((String::new(), Op::QuestionUnanswer))
        })
    }

    /// `question clarify <qid> [--note TEXT]` (TCK-6cbv): flag an OPEN
    /// question as needing more context (the note already normalized by
    /// the caller: `None` = no note). A flagged question with the same note
    /// → Invalid (already flagged); a different note replaces it. Not a
    /// decision: the status stays `open`. The stamp is strictly after every
    /// date the question carries. Bumps the ticket's `modified_at` only.
    pub fn clarify_question(
        &self,
        ticket_id: &str,
        qid: &str,
        note: Option<&str>,
    ) -> Result<QuestionView, TicketError> {
        self.question_op(ticket_id, qid, |qid, view| {
            let question = &view.question;
            match question.status.as_str() {
                "open" => {}
                "answered" => {
                    return Err(TicketError::new(
                        ErrorKind::Invalid,
                        format!(
                            "question {qid} is answered — clarify asks before a decision; \
                             unapprove/unanswer first (`question unapprove {qid}`, \
                             `question unanswer {qid}`)"
                        ),
                    ))
                }
                _ => {
                    return Err(TicketError::new(
                        ErrorKind::Invalid,
                        format!(
                            "question {qid} is resolved — clarify asks before a decision; \
                             reopen it first (`question reopen {qid}`)"
                        ),
                    ))
                }
            }
            if question.clarify_at.is_some() && question.clarify_note.as_deref() == note {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!("question {qid} is already flagged for clarification"),
                ));
            }
            Ok((
                monotonic_after(latest_question_date(view), &now_utc()),
                Op::QuestionClarify {
                    note: note.map(str::to_string),
                },
            ))
        })
    }

    /// `question unclarify <qid>` (TCK-6cbv): withdraw the clarify flag —
    /// anyone may (the agent too: "the context is already there"). An
    /// unflagged question → Invalid. Bumps the ticket's `modified_at` only.
    pub fn unclarify_question(
        &self,
        ticket_id: &str,
        qid: &str,
    ) -> Result<QuestionView, TicketError> {
        self.question_op(ticket_id, qid, |qid, view| {
            if view.question.clarify_at.is_none() {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!("question {qid} has no clarify request"),
                ));
            }
            Ok((String::new(), Op::QuestionUnclarify))
        })
    }

    /// One single-event question op (TCK-6cbv) in ONE `BEGIN IMMEDIATE`:
    /// the live ticket, the backfill, the question (legacy ids resolve),
    /// then `decide` — the op's guards — returns the event's date floor
    /// (`""` = none) and op, which is appended; the ticket's `modified_at`
    /// bumps and the updated view is returned. A refusal writes nothing.
    fn question_op(
        &self,
        ticket_id: &str,
        qid: &str,
        decide: impl FnOnce(&str, &QuestionView) -> Result<(String, Op), TicketError>,
    ) -> Result<QuestionView, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            backfill_ticket_tx(conn, ticket_id)?;
            let qid = &resolve_id_tx(conn, ticket_id, qid, "questions")?;
            let view = require_question(conn, ticket_id, qid)?;
            let (floor, op) = decide(qid, &view)?;
            append_local_tx(conn, &ticket, qid, &floor, self.actor().as_deref(), op)?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            require_question(conn, ticket_id, qid)
        })();
        self.finish_tx(result)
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
            backfill_ticket_tx(conn, ticket_id)?;
            let qid = &resolve_id_tx(conn, ticket_id, qid, "questions")?;
            let view = require_question(conn, ticket_id, qid)?;
            if view.question.status == "resolved" {
                return Err(resolved_terminal_error(qid, "answer"));
            }
            let floor = monotonic_after(latest_question_date(&view), &now_utc());
            append_local_tx(
                conn,
                &ticket,
                qid,
                &floor,
                self.actor().as_deref(),
                Op::QuestionAnswer {
                    text: text.to_string(),
                },
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            // TCK-0016: the answer text is searchable (it rides the
            // question's single index row — the fold apply reindexed).
            require_question(conn, ticket_id, qid)
        })();
        self.finish_tx(result)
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
            backfill_ticket_tx(conn, ticket_id)?;
            let qid = &resolve_id_tx(conn, ticket_id, qid, "questions")?;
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
                    // The basis: the last decision this clone folded.
                    let basis = fold_tx(conn, ticket_id)?
                        .question(qid)
                        .map(|q| q.last_decision.clone())
                        .unwrap_or_default();
                    append_local_tx(
                        conn,
                        &ticket,
                        qid,
                        "",
                        self.actor().as_deref(),
                        Op::QuestionResolve { basis },
                    )?;
                    bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
                    // TCK-0016: resolve changes no searchable text — no
                    // reindex. Logged decision.
                    require_question(conn, ticket_id, qid)
                }
            }
        })();
        self.finish_tx(result)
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
            backfill_ticket_tx(conn, ticket_id)?;
            let qid = &resolve_id_tx(conn, ticket_id, qid, "questions")?;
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
            // The fold clears every approval and lands in answered (answer
            // text kept) or open, stamping `revised_at` = the event's `at`.
            let floor = monotonic_after(latest_question_date(&view), &now_utc());
            append_local_tx(
                conn,
                &ticket,
                qid,
                &floor,
                self.actor().as_deref(),
                Op::QuestionReopen,
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            // Reopen changes no searchable text (the answer and the option
            // texts stay) — no reindex, the resolve rule.
            require_question(conn, ticket_id, qid)
        })();
        self.finish_tx(result)
    }
}

/// The latest date a question carries — its creation, answer, last
/// reopen, (TCK-sydn) last edit or (TCK-6cbv) standing clarify request —
/// the anchor the next answer/reopen/edit/clarify date must strictly
/// follow.
fn latest_question_date(view: &QuestionView) -> &str {
    let question = &view.question;
    [
        question.answer_date.as_deref(),
        question.revised_at.as_deref(),
        question.edited_at.as_deref(),
        question.clarify_at.as_deref(),
    ]
    .into_iter()
    .flatten()
    .fold(question.date.as_str(), |latest, date| latest.max(date))
}

/// The body a question asks today — what an edit is compared against.
fn body_of(view: &QuestionView) -> QuestionBody {
    let question = &view.question;
    QuestionBody {
        text: question.question.clone(),
        context: question.context.clone(),
        suggestions: view
            .suggestions
            .iter()
            .map(|suggestion| OptionBody {
                text: suggestion.text.clone(),
                detail: suggestion.detail.clone(),
            })
            .collect(),
        recommended: question.recommended_option,
        default: question.default_option,
        blocking: question.blocking,
        multiple: question.multiple,
    }
}

/// TCK-y72z: the derived `decided_at` column of every question SELECT
/// (alias `q`) — the `at` of the latest decision event while the status is
/// `answered` or `resolved`, NULL while `open`. A reopen, resolve, edit or
/// clarify is not a decision event; `MAX(at)` over the log is the fold's own
/// order, so it cannot drift from the status. Covered by
/// `idx_discussion_events_entity`.
const DECIDED_AT_SQL: &str = "CASE WHEN q.status = 'open' THEN NULL ELSE \
     (SELECT MAX(e.at) FROM discussion_events e WHERE e.ticket = q.ticket AND e.entity = q.id \
     AND e.op IN ('question.answer','question.approve','question.unapprove','question.unanswer')) \
     END AS decided_at";

/// Fetch one question (with suggestions) scoped to its ticket, mapping
/// absence to NotFound.
fn require_question(
    conn: &Connection,
    ticket_id: &str,
    qid: &str,
) -> Result<QuestionView, TicketError> {
    let question = conn
        .query_row(
            &format!(
                "SELECT id, ticket, date, status, question, answer_date, answer_text, revised_at, \
                     asked_by, answered_by, resolved_by, revised_by, \
                     context, recommended_option, default_option, blocking, multiple, edited_at, edited_by, clarify_at, clarify_note, clarify_by, \
                     (SELECT old FROM discussion_aliases a WHERE a.ticket = q.ticket AND a.new = q.id) AS was, {DECIDED_AT_SQL} \
             FROM questions q WHERE ticket = ?1 AND id = ?2"
            ),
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
        "SELECT question, idx, text, detail, approved FROM suggestions WHERE question = ?1 \
         ORDER BY idx",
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
        "SELECT question, idx, text, detail, approved FROM suggestions \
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
        was: row.get("was")?,
        asked_by: row.get("asked_by")?,
        answered_by: row.get("answered_by")?,
        resolved_by: row.get("resolved_by")?,
        revised_by: row.get("revised_by")?,
        context: row.get("context")?,
        recommended_option: row.get("recommended_option")?,
        default_option: row.get("default_option")?,
        blocking: row.get::<_, i64>("blocking")? != 0,
        multiple: row.get::<_, i64>("multiple")? != 0,
        edited_at: row.get("edited_at")?,
        edited_by: row.get("edited_by")?,
        clarify_at: row.get("clarify_at")?,
        clarify_note: row.get("clarify_note")?,
        clarify_by: row.get("clarify_by")?,
        decided_at: row.get("decided_at")?,
    })
}

/// One project-inbox SELECT row before its suggestions are attached.
struct ProjectRowParts {
    question: Question,
    title: String,
    ticket_deleted: bool,
    ticket_status: String,
    ticket_theme: Option<String>,
    description: String,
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
        description: row.get("ticket_description")?,
    })
}

/// Map a `suggestions` row onto [`Suggestion`].
fn map_suggestion(row: &Row<'_>) -> rusqlite::Result<Suggestion> {
    Ok(Suggestion {
        question: row.get("question")?,
        idx: row.get("idx")?,
        text: row.get("text")?,
        detail: row.get("detail")?,
        approved: row.get::<_, i64>("approved")? != 0,
    })
}

/// `--suggestion N` / `unapprove N` outside `1..=len` (1-based).
fn check_range(qid: &str, suggestion: usize, len: usize) -> Result<(), TicketError> {
    if suggestion >= 1 && suggestion <= len {
        return Ok(());
    }
    Err(TicketError::new(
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
    })))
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
