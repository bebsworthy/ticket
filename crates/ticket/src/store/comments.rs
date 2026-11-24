//! Comment storage (TCK-0013, SPEC §4.2): CRUD over the `comments` table,
//! the lifecycle toggles, and the in-transaction re-anchoring write
//! (TCK-0014).
//!
//! **The log is the source of truth (TCK-0131).** Every op appends ONE
//! event to the ticket's discussion log and re-applies the fold
//! (`store/discussion.rs`) inside the same `BEGIN IMMEDIATE` — the row a
//! local op writes is, by construction, the row a replay of the same event
//! on another clone writes. Ids are random (`c-7k2m9xq`, TCK-0128's
//! generator, drawn and collision-checked inside the transaction); a legacy
//! `c-000123` resolves through `discussion_aliases`. Rows order by their
//! add stamp `(created_at, created_n, id)`.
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
//! rows whose anchors are history. Anchors are local cache: they are never
//! logged, and replay never touches them on an existing row.
//!
//! **Invariance (TCK-0013 spec, MUST hold):** every comment op — add, close,
//! reopen, edit, remove — bumps the ticket's `modified_at` (strictly
//! monotonic, the TCK-0004 rule) and touches NOTHING else on the ticket row:
//! `desc_hash`/`spec_hash`/`revision` are never recomputed or rewritten
//! (revision excludes comments, TCK-0005). The command layer appends the
//! event's line to `discussion.jsonl` after the commit (TCK-0131 — the
//! only mirror file a comment op writes). Soft-deleted tickets refuse
//! comment ops (restore first); `list` works on them.

use rusqlite::{params, Connection, Row};

use crate::clock::{monotonic_after, now_utc};
use crate::comments::{
    extract_anchor_text, reanchor, validate_anchor, validate_order, Anchor, ReanchorReport,
};
use crate::error::{ErrorKind, TicketError};
use crate::model::Comment;

use crate::discussion::Op;

use super::discussion::{append_local_tx, backfill_ticket_tx, draw_id_tx, resolve_id_tx};
use super::tickets::{deleted_mutation_error, require_ticket};
use super::{ContentTarget, Store};

/// The document a comment anchors to (TCK-5mw7). The `target` column's CHECK
/// predates the report, so a report comment is stored as `target = 'spec'`
/// with `doc = 'report'`, and no query on live rows reads `target` alone.
const TARGET: &str = "COALESCE(doc, target)";

/// The columns of [`map_comment`], for a `SELECT … FROM comments`.
fn columns() -> String {
    format!(
        "id, ticket, date, {TARGET} AS target, target_revision, from_lc, to_lc, src_text, text, \
         status, drifted, deleted_at, actor"
    )
}

/// `target` as its stored `(target, doc)` columns ([`TARGET`]).
pub(super) fn stored_target(target: ContentTarget) -> (&'static str, Option<&'static str>) {
    match target {
        ContentTarget::Desc | ContentTarget::Spec => (target.as_str(), None),
        ContentTarget::Report => (ContentTarget::Spec.as_str(), Some(target.as_str())),
    }
}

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
        let doc_name = target.doc_name();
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

            // TCK-0131: a random id drawn inside this transaction, and the
            // `comment.add` event whose fold inserts the row (its `rev` is
            // the current document hash, so it lands verbatim).
            backfill_ticket_tx(conn, ticket_id)?;
            let id = draw_id_tx(conn, "c", &|| self.draw_discussion_bits())?;
            let now = now_utc();
            append_local_tx(
                conn,
                &ticket,
                &id,
                "",
                self.actor().as_deref(),
                Op::CommentAdd {
                    target: target.as_str().to_string(),
                    rev: target.hash(&ticket).to_string(),
                    from: from.to_string(),
                    to: to.to_string(),
                    src: extracted,
                    text: text.to_string(),
                    was: None,
                },
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            require_comment(conn, ticket_id, &id).map(|comment| (comment, mismatch))
        })();
        self.finish_tx(result)
    }

    /// List a ticket's comments (creation order: `created_at, created_n,
    /// id`), optionally filtered.
    pub fn list_comments(
        &self,
        ticket_id: &str,
        filter: &CommentFilter,
    ) -> Result<Vec<Comment>, TicketError> {
        let mut clauses = vec!["ticket = ?1".to_string()];
        let mut values = vec![ticket_id.to_string()];
        if let Some(target) = filter.target {
            values.push(target.as_str().to_string());
            clauses.push(format!("{TARGET} = ?{}", values.len()));
        }
        if let Some(status) = filter.status {
            values.push(status.to_string());
            clauses.push(format!("status = ?{}", values.len()));
        }
        if !filter.include_deleted {
            clauses.push("deleted_at IS NULL".to_string());
        }
        let sql = format!(
            "SELECT {} FROM comments WHERE {} ORDER BY created_at, created_n, id",
            columns(),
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
    /// `task show` render set (every target; drift is computed at read time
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
            backfill_ticket_tx(conn, ticket_id)?;
            let cid = &resolve_id_tx(conn, ticket_id, cid, "comments")?;
            let comment = require_comment(conn, ticket_id, cid)?;
            if comment.status == want {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!("comment {} is already {verb}", comment.id),
                ));
            }
            let now = now_utc();
            let op = if reopen {
                Op::CommentReopen
            } else {
                Op::CommentClose
            };
            append_local_tx(conn, &ticket, cid, "", self.actor().as_deref(), op)?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            // TCK-0016: close/reopen changes no searchable text (closed
            // comments stay searchable — they still render as the collapsed
            // summary line's ids and their text remains ticket content), so
            // the fold apply reindexes nothing. Logged decision.
            require_comment(conn, ticket_id, cid)
        })();
        self.finish_tx(result)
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
            backfill_ticket_tx(conn, ticket_id)?;
            let cid = &resolve_id_tx(conn, ticket_id, cid, "comments")?;
            let comment = require_comment(conn, ticket_id, cid)?;
            // The edit date is strictly after the comment's last touch.
            let floor = monotonic_after(&comment.date, &now_utc());
            append_local_tx(
                conn,
                &ticket,
                cid,
                &floor,
                self.actor().as_deref(),
                Op::CommentEdit {
                    text: text.to_string(),
                },
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            // TCK-0016: the edited text replaces the old tokens (the fold
            // apply reindexed).
            require_comment(conn, ticket_id, cid)
        })();
        self.finish_tx(result)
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
            backfill_ticket_tx(conn, ticket_id)?;
            let cid = &resolve_id_tx(conn, ticket_id, cid, "comments")?;
            // NotFound (or already-removed) when the row is not visible.
            require_comment(conn, ticket_id, cid)?;
            let now = now_utc();
            append_local_tx(
                conn,
                &ticket,
                cid,
                "",
                self.actor().as_deref(),
                Op::CommentRemove,
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            // TCK-0016: the removed comment must stop matching immediately —
            // the fold apply reindexed (its row drops out).
            // Re-read including the tombstone we just wrote (the visible-only
            // lookup would hide the row this op exists to produce).
            comment_row_including_removed(conn, ticket_id, cid)
        })();
        self.finish_tx(result)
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

/// The target document's visible comments (creation order) inside the
/// content-write transaction — the re-anchoring input set. Soft-deleted
/// rows are excluded (hidden history), drifted rows included (drift is not
/// terminal).
fn target_comments_in_tx(
    conn: &Connection,
    ticket_id: &str,
    target: ContentTarget,
) -> Result<Vec<Comment>, TicketError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM comments WHERE ticket = ?1 AND {TARGET} = ?2 AND deleted_at IS NULL \
         ORDER BY created_at, created_n, id",
        columns()
    ))?;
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
            "SELECT {} FROM comments WHERE ticket = ?1 AND id = ?2 {visibility_clause}",
            columns()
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
        actor: row.get("actor")?,
    })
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
