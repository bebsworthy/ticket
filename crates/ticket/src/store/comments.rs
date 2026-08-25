//! Comment storage (TCK-0013, SPEC §4.2): CRUD over the schema-v1
//! `comments` table, comment-id allocation, the lifecycle toggles, and the
//! in-transaction re-anchoring write (TCK-0014).
//!
//! **ID allocation** follows the TCK-0002/TCK-0004 pattern (journal:
//! mandatory for this ticket): the counter read-increment and the comment
//! INSERT run inside **one `BEGIN IMMEDIATE` transaction** — never the
//! committing `next_id` helper followed by a separate insert. A rolled-back
//! number was never assigned; the next add takes it (no gap on failure, no
//! reuse of a live id — gaps arise only from `purge`). Ids render as
//! `c-%06d` (`c-000123`, SPEC §4.2's spelling: six digits).
//!
//! **Anchor validation runs inside the write transaction**, against the
//! document row the same transaction reads — the anchors name the CURRENT
//! stored canonical document, never a stale copy.
//!
//! **Re-anchoring (TCK-0014) runs inside the content-write transaction**
//! (`set_ticket_content` → [`reanchor_in_tx`]): the pure engine
//! (`comments::reanchor`) resolves each of the target document's visible
//! comments and this module persists the outcomes, so the ticket row and
//! the comment rows commit — or roll back — atomically. Re-anchored rows
//! get fresh positions + `target_revision` = the new document hash +
//! `drifted = 0`; unresolved rows get `drifted = 1` and keep their
//! positions and hash (archaeology); `src_text` is never rewritten.
//! Removed (soft-deleted) comments are NOT re-anchored — they are hidden
//! rows whose anchors are history.
//!
//! **Invariance (TCK-0013 spec, MUST hold):** every comment op — add, close,
//! reopen, edit, remove — bumps the ticket's `modified_at` (strictly
//! monotonic, the TCK-0004 rule) and touches NOTHING else on the ticket row:
//! `desc_hash`/`spec_hash`/`revision` are never recomputed or rewritten
//! (revision excludes comments, TCK-0005), and no `mirror_state` row or file
//! is ever written (comments are DB-only, Q-034; counts and sections render
//! at read time). Soft-deleted tickets refuse comment ops (restore first);
//! `list` works on them.

use rusqlite::{params, Connection, Row};

use crate::clock::{monotonic_after, now_utc};
use crate::comments::{
    extract_anchor_text, reanchor, validate_anchor, validate_order, Anchor, ReanchorReport,
};
use crate::error::{ErrorKind, TicketError};
use crate::model::Comment;

use super::tickets::{deleted_mutation_error, finish_tx, require_ticket};
use super::{ContentTarget, Store};

/// `comment list` filters (all fields AND together; `None`/false = no
/// filter).
#[derive(Debug, Clone, Copy, Default)]
pub struct CommentFilter {
    /// Only comments on this document.
    pub target: Option<ContentTarget>,
    /// Only comments in this status (`"open"` | `"closed"`).
    pub status: Option<&'static str>,
    /// Include soft-deleted comments (the `--all` visibility flag).
    pub include_deleted: bool,
}

/// `c-%06d` — six zero-padded digits (SPEC §4.2's `c-000123`; padding is a
/// render concern, the counter stays a plain number).
pub fn format_comment_id(num: i64) -> String {
    format!("c-{:0>6}", num)
}

impl Store {
    /// Add an anchored comment (see the module docs for the invariants).
    /// `src_hint` is the optional `--src-text` cross-check: the stored
    /// `src_text` is always the EXTRACTED text; the returned bool says the
    /// hint mismatched (the caller warns — extraction is truth, SPEC §4.2 in
    /// reverse). Returns the stored row.
    pub fn add_comment(
        &self,
        ticket_id: &str,
        target: ContentTarget,
        from: Anchor,
        to: Anchor,
        src_hint: Option<&str>,
        text: &str,
    ) -> Result<(Comment, bool), TicketError> {
        let doc_name = match target {
            ContentTarget::Desc => "description",
            ContentTarget::Spec => "spec",
        };
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            let doc = target.document(&ticket).to_string();
            validate_anchor("--from", doc_name, &doc, from)?;
            validate_anchor("--to", doc_name, &doc, to)?;
            validate_order(doc_name, from, to)?;
            let extracted = extract_anchor_text(&doc, from, to);
            let mismatch = src_hint.is_some_and(|hint| hint != extracted);

            // TCK-0002/TCK-0004 allocation pattern: ensure-seed, then
            // read-increment via RETURNING, then INSERT — all inside this
            // one transaction.
            conn.execute(
                "INSERT INTO counters(name, value) VALUES ('comment', 0) \
                 ON CONFLICT DO NOTHING",
                (),
            )?;
            let num: i64 = conn.query_row(
                "UPDATE counters SET value = value + 1 WHERE name = 'comment' \
                 RETURNING value",
                (),
                |row| row.get(0),
            )?;
            let id = format_comment_id(num);
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM comments WHERE id = ?1)",
                params![id],
                |row| row.get(0),
            )?;
            if exists {
                return Err(TicketError::new(
                    ErrorKind::Conflict,
                    format!(
                        "comment id {id} already exists (the comment counter is behind the \
                         data — never reuse ids; fix the counters table manually)"
                    ),
                ));
            }
            let now = now_utc();
            conn.execute(
                "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, \
                 to_lc, src_text, text, status, drifted) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, \
                 ?8, ?9, 'open', 0)",
                params![
                    id,
                    ticket_id,
                    now,
                    target.as_str(),
                    content_hash(target, &ticket),
                    from.to_string(),
                    to.to_string(),
                    extracted,
                    text,
                ],
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            // TCK-0016: the new comment's text enters the index in this same
            // transaction.
            super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
            require_comment(conn, ticket_id, &id).map(|comment| (comment, mismatch))
        })();
        finish_tx(conn, result)
    }

    /// List a ticket's comments (id-ascending), optionally filtered.
    pub fn list_comments(
        &self,
        ticket_id: &str,
        filter: &CommentFilter,
    ) -> Result<Vec<Comment>, TicketError> {
        let mut clauses = vec!["ticket = ?1".to_string()];
        let mut values = vec![ticket_id.to_string()];
        if let Some(target) = filter.target {
            values.push(target.as_str().to_string());
            clauses.push(format!("target = ?{}", values.len()));
        }
        if let Some(status) = filter.status {
            values.push(status.to_string());
            clauses.push(format!("status = ?{}", values.len()));
        }
        if !filter.include_deleted {
            clauses.push("deleted_at IS NULL".to_string());
        }
        let sql = format!(
            "SELECT id, ticket, date, target, target_revision, from_lc, to_lc, src_text, \
             text, status, drifted, deleted_at FROM comments WHERE {} ORDER BY id",
            clauses.join(" AND ")
        );
        let conn = &self.conn;
        let mut stmt = conn.prepare(&sql)?;
        let comments = stmt
            .query_map(rusqlite::params_from_iter(values.iter()), map_comment)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(comments)
    }

    /// The ticket's visible (non-deleted) comments, id-ascending — the
    /// `task show` render set (both targets; drift is computed at read time
    /// by the caller).
    pub fn ticket_comments_for_show(&self, ticket_id: &str) -> Result<Vec<Comment>, TicketError> {
        self.list_comments(ticket_id, &CommentFilter::default())
    }

    /// `comment close|reopen <cid>`: set the status. Same-status toggles are
    /// Invalid (idempotent-error semantics, the restore rule); removed
    /// comments are NotFound (they are hidden — `comment list --all` shows
    /// them); soft-deleted tickets refuse (restore first). Bumps the
    /// ticket's `modified_at` only.
    pub fn set_comment_status(
        &self,
        ticket_id: &str,
        cid: &str,
        reopen: bool,
    ) -> Result<Comment, TicketError> {
        let (want, verb) = if reopen {
            ("open", "reopened")
        } else {
            ("closed", "closed")
        };
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            let comment = require_comment(conn, ticket_id, cid)?;
            if comment.status == want {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!("comment {} is already {verb}", comment.id),
                ));
            }
            let now = now_utc();
            conn.execute(
                "UPDATE comments SET status = ?1 WHERE id = ?2",
                params![want, cid],
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            // TCK-0016: close/reopen changes no searchable text (closed
            // comments stay searchable — they still render as the collapsed
            // summary line's ids and their text remains ticket content), so
            // no reindex runs. Logged decision.
            require_comment(conn, ticket_id, cid)
        })();
        finish_tx(conn, result)
    }

    /// `comment edit <cid>`: rewrite the text and set `date` to now (v1:
    /// `date` = last touch — one column, documented in this ticket's spec;
    /// `edited_date` can follow in a v2 migration). Bumps the ticket's
    /// `modified_at` only.
    pub fn edit_comment(
        &self,
        ticket_id: &str,
        cid: &str,
        text: &str,
    ) -> Result<Comment, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            let comment = require_comment(conn, ticket_id, cid)?;
            let date = monotonic_after(&comment.date, &now_utc());
            conn.execute(
                "UPDATE comments SET text = ?1, date = ?2 WHERE id = ?3",
                params![text, date, cid],
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            // TCK-0016: the edited text replaces the old tokens.
            super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
            require_comment(conn, ticket_id, cid)
        })();
        finish_tx(conn, result)
    }

    /// `comment remove <cid>`: soft delete — sets `deleted_at`, hidden from
    /// every surface except `comment list --all`. Idempotent-error on an
    /// already-removed comment. Bumps the ticket's `modified_at` only.
    pub fn remove_comment(&self, ticket_id: &str, cid: &str) -> Result<Comment, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            // NotFound (or already-removed) when the row is not visible.
            require_comment(conn, ticket_id, cid)?;
            let now = now_utc();
            conn.execute(
                "UPDATE comments SET deleted_at = ?1 WHERE id = ?2",
                params![now, cid],
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            // TCK-0016: the removed comment must stop matching immediately —
            // reindex drops its row.
            super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
            // Re-read including the tombstone we just wrote (the visible-only
            // lookup would hide the row this op exists to produce).
            comment_row_including_removed(conn, ticket_id, cid)
        })();
        finish_tx(conn, result)
    }
}

/// TCK-0014: re-anchor the target document's visible comments **inside the
/// caller's `BEGIN IMMEDIATE`** (the content-write transaction — the ticket
/// row and the comment rows commit or roll back together). Runs the pure
/// engine over `(old_doc, new_doc)` and persists each outcome: re-anchored
/// → fresh positions + `target_revision` = the new document hash +
/// `drifted = 0`; unresolved → `drifted = 1`, everything else kept (the
/// stale positions and hash are archaeology; the text may reappear in a
/// later edit and un-drift). `src_text` is never rewritten. A target with
/// no visible comments is a zero-write default report.
pub(super) fn reanchor_in_tx(
    conn: &Connection,
    ticket_id: &str,
    target: ContentTarget,
    old_doc: &str,
    new_doc: &str,
) -> Result<ReanchorReport, TicketError> {
    let comments = target_comments_in_tx(conn, ticket_id, target)?;
    if comments.is_empty() {
        return Ok(ReanchorReport::default());
    }
    let report = reanchor(old_doc, new_doc, &comments);
    for outcome in &report.outcomes {
        if outcome.drifted {
            // Positions + target_revision stay; the flag moves only when it
            // must (an already-drifted row is not rewritten).
            conn.execute(
                "UPDATE comments SET drifted = 1 WHERE id = ?1 AND drifted = 0",
                params![outcome.comment_id],
            )?;
        } else {
            conn.execute(
                "UPDATE comments SET from_lc = ?1, to_lc = ?2, target_revision = ?3, \
                 drifted = 0 WHERE id = ?4",
                params![
                    outcome.from_lc,
                    outcome.to_lc,
                    outcome.target_revision,
                    outcome.comment_id
                ],
            )?;
        }
    }
    Ok(report)
}

/// The target document's visible comments (id-ascending) inside the
/// content-write transaction — the re-anchoring input set. Soft-deleted
/// rows are excluded (hidden history), drifted rows included (drift is not
/// terminal).
fn target_comments_in_tx(
    conn: &Connection,
    ticket_id: &str,
    target: ContentTarget,
) -> Result<Vec<Comment>, TicketError> {
    let mut stmt = conn.prepare(
        "SELECT id, ticket, date, target, target_revision, from_lc, to_lc, src_text, \
         text, status, drifted, deleted_at FROM comments \
         WHERE ticket = ?1 AND target = ?2 AND deleted_at IS NULL ORDER BY id",
    )?;
    let comments = stmt
        .query_map(params![ticket_id, target.as_str()], map_comment)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(comments)
}

/// Fetch one comment row scoped to its ticket, mapping absence — including a
/// soft-deleted row, which every surface hides — to NotFound.
fn require_comment(conn: &Connection, ticket_id: &str, cid: &str) -> Result<Comment, TicketError> {
    comment_row_where(conn, ticket_id, cid, "AND deleted_at IS NULL")
}

/// Fetch one comment row including a tombstoned one (the remove path's
/// re-read); absence (a cid this ticket never had) is still NotFound.
fn comment_row_including_removed(
    conn: &Connection,
    ticket_id: &str,
    cid: &str,
) -> Result<Comment, TicketError> {
    comment_row_where(conn, ticket_id, cid, "")
}

fn comment_row_where(
    conn: &Connection,
    ticket_id: &str,
    cid: &str,
    visibility_clause: &str,
) -> Result<Comment, TicketError> {
    conn.query_row(
        &format!(
            "SELECT id, ticket, date, target, target_revision, from_lc, to_lc, src_text, text, \
             status, drifted, deleted_at FROM comments WHERE ticket = ?1 AND id = ?2 {visibility_clause}"
        ),
        params![ticket_id, cid],
        map_comment,
    )
    .map_err(|err| match err {
        rusqlite::Error::QueryReturnedNoRows => TicketError::new(
            ErrorKind::NotFound,
            format!(
                "comment {cid} not found on ticket {ticket_id} — run `ticket task {ticket_id} \
                 comment list` (removed comments need --all)"
            ),
        ),
        other => other.into(),
    })
}

/// Map a `comments` row onto [`Comment`] (column names are looked up, so the
/// mapping fails loudly if the SELECT and the struct drift apart). The
/// `drifted` column is what re-anchoring persisted (TCK-0014: 0 when the
/// last write re-anchored the comment, 1 when it could not place it);
/// read-time drift is computed against the current document hash by the
/// caller (`comments::is_drifted`) — the two agree after every content
/// write (pinned by test).
fn map_comment(row: &Row<'_>) -> rusqlite::Result<Comment> {
    Ok(Comment {
        id: row.get("id")?,
        ticket: row.get("ticket")?,
        date: row.get("date")?,
        target: row.get("target")?,
        target_revision: row.get("target_revision")?,
        from_lc: row.get("from_lc")?,
        to_lc: row.get("to_lc")?,
        src_text: row.get("src_text")?,
        text: row.get("text")?,
        status: row.get("status")?,
        drifted: row.get::<_, i64>("drifted")? != 0,
        deleted_at: row.get("deleted_at")?,
    })
}

/// The document-hash column `target` names on `ticket` (what anchors pin).
fn content_hash(target: ContentTarget, ticket: &crate::model::Ticket) -> &str {
    match target {
        ContentTarget::Desc => ticket.desc_hash.as_str(),
        ContentTarget::Spec => ticket.spec_hash.as_str(),
    }
}

/// Bump `tickets.modified_at` for one comment or question op — strictly
/// monotonic, and the ONLY ticket-row column such an op ever writes
/// (hashes/revision stay untouched — the hashes.rs modified-only seam; the
/// mirror's `modified:` catches up on the next real mutation). Shared with
/// the questions module (TCK-0015).
pub(super) fn bump_modified_at(
    conn: &Connection,
    ticket_id: &str,
    last: &str,
    now: &str,
) -> Result<(), TicketError> {
    let modified = monotonic_after(last, now);
    let changed = conn.execute(
        "UPDATE tickets SET modified_at = ?1 WHERE id = ?2",
        params![modified, ticket_id],
    )?;
    if changed != 1 {
        return Err(TicketError::new(
            ErrorKind::Storage,
            format!("ticket {ticket_id} vanished mid-transaction"),
        ));
    }
    Ok(())
}
