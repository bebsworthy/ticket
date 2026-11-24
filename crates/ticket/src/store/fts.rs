//! Full-text search index (TCK-0016, SPEC §6): the FTS5 table, the app-side
//! maintenance every write path calls in its own transaction, and the query
//! surface. The index is a plain (non-external-content) fts5 table the store
//! keeps in sync by delete-where-ticket_id + re-insert — no triggers, because
//! every product write already funnels through this layer in one transaction.
//!
//! `ticket_id` is UNINDEXED, so `DELETE FROM fts WHERE ticket_id = ?` scans
//! the whole index — once per reindex, which made fresh-database adoption
//! quadratic (TCK-stcf). Since schema 18 the side table `fts_rows`
//! (fts rowid → ticket id, indexed by ticket) records the owner of every
//! index row these helpers insert, and a ticket's rows are deleted by
//! rowid. A row the map does not know (only a raw SQL write outside this
//! module could make one) is left behind; `sync --reindex` clears both
//! tables and rebuilds.
//!
//! **Logged design decisions** (this ticket's journal/report):
//! - Tokenizer: `unicode61` with `-` and `_` as token characters (one
//!   `tokenchars` per char — the bundled FTS5 rejects two arguments on a
//!   single `tokenchars`) plus `remove_diacritics 1`, so `PRJ-0042`,
//!   `kebab-case`, and `snake_case` are single tokens (acceptance). NOTE the
//!   FTS5 **query parser** does not honor tokenchars: bare `PRJ-0042` in a
//!   query string parses as a column reference and errors, so the search
//!   command quotes hyphenated barewords before MATCH (see
//!   [`crate::search::normalize_query`]). Verified against the bundled build.
//! - CJK: unicode61 treats a consecutive CJK run as ONE token (contrary to
//!   the spec's "per-char" assumption — logged); matching part of a run
//!   needs the prefix form (`中文*`). Documented in `ticket search --help`.
//! - Chunking (spec): description/spec/report split on blank lines into paragraphs,
//!   hard-split at ~2 KB; title is one row; each visible comment is one row
//!   (open or closed — both render); each question is one row whose body is
//!   the question text, then (TCK-97av) its context and each option's text
//!   and detail, then the answer text, the present parts joined by `\n\n`
//!   (all searchable through the single `question` source the spec's scope
//!   enum names). Removed (soft-deleted) comments are never indexed.
//! - Soft-deleted tickets have no rows at all (deleted exclusion is
//!   structural); restore reinserts; purge drops the rows with the ticket.
//! - Ranking: `CASE source WHEN 'title' THEN 5.0 ELSE 1.0 END * bm25(fts)`
//!   — the DDL has a single indexed `body` column, so the spec's title 5.0 /
//!   others 1.0 weighting cannot ride the per-column bm25 arguments; the
//!   app-side factor is the simplest correct implementation. bm25 values are
//!   negative and lower = better, so multiplying title rows by 5.0 boosts
//!   them (more negative = ranks first under ascending ORDER BY).

use std::collections::HashMap;

use rusqlite::types::Value as SqlValue;
use rusqlite::{params, Connection, Row};

use crate::error::{ErrorKind, TicketError};

use super::Store;

/// Schema v2 DDL (spec-exact): the FTS5 table with the join key and source
/// tag unindexed, `body` the one indexed column, and the tokenizer config
/// above. Lives here next to its maintenance code; schema.rs references it
/// from migration step 2.
pub(crate) const SCHEMA_V2_DDL: &str =
    "CREATE VIRTUAL TABLE fts USING fts5(ticket_id UNINDEXED, source UNINDEXED, body, \
     tokenize = 'unicode61 tokenchars ''-'' tokenchars ''_'' remove_diacritics 1');";

/// `fts.source` values (the spec's scope enum, singular spellings).
pub const SOURCE_TITLE: &str = "title";
pub const SOURCE_DESC: &str = "desc";
pub const SOURCE_SPEC: &str = "spec";
pub const SOURCE_REPORT: &str = "report";
pub const SOURCE_COMMENT: &str = "comment";
pub const SOURCE_QUESTION: &str = "question";
/// TCK-0086: one row per live asset — filename plus caption (searching
/// "screenshot" finds the ticket). Body is `<filename>\n<caption>` when a
/// caption exists, the bare filename otherwise.
pub const SOURCE_ASSET: &str = "asset";

/// Hard ceiling for one description/spec/report chunk (~2 KB, char-boundary safe).
const CHUNK_MAX_BYTES: usize = 2048;

/// One search hit: a single matching `fts` row with its snippet and its
/// (title-boosted) bm25 score — lower is better, like raw bm25.
#[derive(Debug, Clone, PartialEq)]
pub struct FtsHit {
    pub ticket_id: String,
    pub source: String,
    pub snippet: String,
    pub score: f64,
}

/// One raw index row (the maintenance property test and the reindex
/// equivalence test dump-compare these against expected content).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FtsRow {
    pub ticket_id: String,
    pub source: String,
    pub body: String,
}

/// Split a description/spec/report document into index chunks (spec): blank-line
/// paragraphs, each trimmed; paragraphs longer than [`CHUNK_MAX_BYTES`]
/// bytes are hard-split at char boundaries. Deterministic — reindexing the
/// same document always produces byte-identical chunks (the
/// incremental ≡ rebuild equivalence depends on it). Public for the
/// maintenance property test's expectation builder.
pub fn chunk_body(doc: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    for paragraph in doc.split("\n\n") {
        let trimmed = paragraph.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.len() <= CHUNK_MAX_BYTES {
            chunks.push(trimmed.to_string());
            continue;
        }
        let mut current = String::new();
        for ch in trimmed.chars() {
            if current.len() + ch.len_utf8() > CHUNK_MAX_BYTES && !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            current.push(ch);
        }
        if !current.is_empty() {
            chunks.push(current);
        }
    }
    chunks
}

/// The index rows for one ticket's current renderable content, in a fixed
/// order (title, desc chunks, spec chunks, report chunks, comments, questions, assets in
/// creation order) — deterministic output keeps rebuild ≡ incremental.
fn rows_for_ticket(
    conn: &Connection,
    ticket: &IndexedDoc,
) -> Result<Vec<(&'static str, String)>, TicketError> {
    rows_at(conn, ticket, Level::Current)
}

/// The schema an index write runs at. The two migration hooks read only the
/// columns that exist at theirs; every other caller is at [`Level::Current`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    /// The v2 backfill.
    V2,
    /// The v19 hook.
    V19,
    Current,
}

/// [`rows_for_ticket`]; at [`Level::V2`] the frozen v2 backfill runs on a
/// schema-1 database: no creation-order columns yet (v13) and no `assets`
/// table (v6), so it orders the discussion rows by id and has no asset rows
/// to index. The rows are the same set either way (TCK-zx2w: the prefix
/// matrix caught the v2 hook selecting v13 columns once they existed).
fn rows_at(
    conn: &Connection,
    ticket: &IndexedDoc,
    level: Level,
) -> Result<Vec<(&'static str, String)>, TicketError> {
    let mut rows = vec![(SOURCE_TITLE, ticket.title.clone())];
    for body in chunk_body(&ticket.description) {
        rows.push((SOURCE_DESC, body));
    }
    for body in chunk_body(&ticket.spec) {
        rows.push((SOURCE_SPEC, body));
    }
    for body in chunk_body(&ticket.report) {
        rows.push((SOURCE_REPORT, body));
    }
    let mut stmt = conn.prepare(if level == Level::V2 {
        "SELECT text FROM comments WHERE ticket = ?1 AND deleted_at IS NULL ORDER BY id"
    } else {
        "SELECT text FROM comments WHERE ticket = ?1 AND deleted_at IS NULL \
         ORDER BY created_at, created_n, id"
    })?;
    let comments = stmt
        .query_map(params![ticket.id], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for body in comments {
        rows.push((SOURCE_COMMENT, body));
    }
    if level == Level::V2 {
        let mut stmt = conn.prepare(
            "SELECT question, answer_text FROM questions WHERE ticket = ?1 ORDER BY date, id",
        )?;
        let question_bodies = stmt
            .query_map(params![ticket.id], |row| {
                let question: String = row.get(0)?;
                let answer: Option<String> = row.get(1)?;
                Ok(match answer {
                    Some(answer) => format!("{question}\n\n{answer}"),
                    None => question,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for body in question_bodies {
            rows.push((SOURCE_QUESTION, body));
        }
        return Ok(rows);
    }
    for body in question_bodies(conn, &ticket.id)? {
        rows.push((SOURCE_QUESTION, body));
    }
    // TCK-0086: one row per live asset — the filename plus its caption, so
    // `ticket search screenshot` lands on the ticket that carries one.
    // Deleted assets are excluded (hidden from every surface, the house
    // rule); soft delete/restore/purge reindex through the shared helpers.
    let mut stmt = conn.prepare(
        "SELECT filename, caption FROM assets WHERE ticket = ?1 AND deleted_at IS NULL \
         ORDER BY created_at, id",
    )?;
    let asset_bodies = stmt
        .query_map(params![ticket.id], |row| {
            let filename: String = row.get(0)?;
            let caption: Option<String> = row.get(1)?;
            Ok(match caption {
                Some(caption) => format!("{filename}\n{caption}"),
                None => filename,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for body in asset_bodies {
        rows.push((SOURCE_ASSET, body));
    }
    Ok(rows)
}

/// One index row per question (TCK-97av, schema 19+): the question, its
/// context, each option's text and detail, then the answer — the present
/// parts joined by blank lines, creation order.
fn question_bodies(conn: &Connection, ticket: &str) -> Result<Vec<String>, TicketError> {
    let mut stmt = conn.prepare(
        "SELECT s.question, s.text, s.detail FROM suggestions s JOIN questions q \
         ON q.id = s.question WHERE q.ticket = ?1 ORDER BY s.question, s.idx",
    )?;
    let mut options: HashMap<String, Vec<String>> = HashMap::new();
    let rows = stmt.query_map(params![ticket], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?;
    for row in rows {
        let (question, text, detail) = row?;
        let parts = options.entry(question).or_default();
        parts.push(text);
        parts.extend(detail);
    }
    let mut stmt = conn.prepare(
        "SELECT id, question, context, answer_text FROM questions WHERE ticket = ?1 \
         ORDER BY date, created_n, id",
    )?;
    let questions = stmt
        .query_map(params![ticket], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(questions
        .into_iter()
        .map(|(id, question, context, answer)| {
            let mut parts = vec![question];
            parts.extend(context);
            parts.extend(options.remove(&id).unwrap_or_default());
            parts.extend(answer);
            parts.join("\n\n")
        })
        .collect())
}

/// The v19 post-migration hook (TCK-97av): re-index every live ticket with
/// at least one question option, whose question row now carries the
/// option texts. Runs at schema 19 ([`Level::V19`]); a later migration that
/// makes the indexing read a newer column must keep this hook valid at
/// level 19 (the prefix matrix catches it).
pub(crate) fn reindex_option_texts_v19(conn: &Connection) -> Result<(), TicketError> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT q.ticket FROM questions q JOIN suggestions s ON s.question = q.id \
         JOIN tickets t ON t.id = q.ticket WHERE t.deleted_at IS NULL ORDER BY 1",
    )?;
    let ids = stmt
        .query_map((), |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in &ids {
        reindex_in_tx(conn, id, Level::V19)?;
    }
    Ok(())
}

/// `reindex_ticket(tx, id)` (spec): delete every index row of the ticket and
/// re-insert the current renderable content. A soft-deleted ticket (and a
/// missing id — defensive) ends with no rows. Must run inside the write's
/// own transaction; every searchable-text write path calls this.
pub(super) fn reindex_ticket_in_tx(conn: &Connection, id: &str) -> Result<(), TicketError> {
    reindex_in_tx(conn, id, Level::Current)
}

/// [`reindex_ticket_in_tx`] at `level`. The frozen v2 backfill runs before
/// `fts_rows` exists; migration 18 backfills the map from its rows.
fn reindex_in_tx(conn: &Connection, id: &str, level: Level) -> Result<(), TicketError> {
    let mapped = level != Level::V2;
    if mapped {
        remove_ticket_rows_in_tx(conn, id)?;
    } else {
        conn.execute("DELETE FROM fts WHERE ticket_id = ?1", params![id])?;
    }
    let ticket = match doc_in_tx(conn, id, level)? {
        Some(ticket) => ticket,
        None => return Ok(()),
    };
    if ticket.deleted {
        return Ok(());
    }
    for (source, body) in rows_at(conn, &ticket, level)? {
        conn.execute(
            "INSERT INTO fts (ticket_id, source, body) VALUES (?1, ?2, ?3)",
            params![id, source, body],
        )?;
        if mapped {
            // OR REPLACE: a rowid freed by a raw wipe of `fts` may be
            // reused; the new owner is the truth.
            conn.execute(
                "INSERT OR REPLACE INTO fts_rows (fts_rowid, ticket_id) VALUES (?1, ?2)",
                params![conn.last_insert_rowid(), id],
            )?;
        }
    }
    Ok(())
}

/// Drop every index row of a ticket (soft delete, purge). Also used by the
/// ticket row's own transaction.
pub(super) fn remove_ticket_rows_in_tx(conn: &Connection, id: &str) -> Result<(), TicketError> {
    // By rowid through the `fts_rows` map (TCK-stcf): an fts5 rowid lookup
    // instead of a scan of the whole index per call.
    let rowids = conn
        .prepare_cached("SELECT fts_rowid FROM fts_rows WHERE ticket_id = ?1")?
        .query_map(params![id], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if rowids.is_empty() {
        return Ok(());
    }
    let mut delete = conn.prepare_cached("DELETE FROM fts WHERE rowid = ?1")?;
    for rowid in rowids {
        delete.execute(params![rowid])?;
    }
    conn.execute("DELETE FROM fts_rows WHERE ticket_id = ?1", params![id])?;
    Ok(())
}

/// The v2 migration backfill: index every non-deleted ticket through the
/// same helpers the live write paths use (journal note — no second
/// indexing path). Runs inside the migration transaction — which is why
/// [`doc_in_tx`] projects a fixed column set instead of mapping the whole
/// (still partially-migrated) ticket row.
pub(crate) fn backfill_v2(conn: &Connection) -> Result<(), TicketError> {
    let mut stmt = conn.prepare("SELECT id FROM tickets WHERE deleted_at IS NULL ORDER BY id")?;
    let ids = stmt
        .query_map((), |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in &ids {
        reindex_in_tx(conn, id, Level::V2)?;
    }
    Ok(())
}

/// What indexing needs from one ticket row (see [`doc_in_tx`]).
struct IndexedDoc {
    id: String,
    title: String,
    description: String,
    spec: String,
    /// Empty below [`Level::Current`]: the column is newer than the hooks.
    report: String,
    deleted: bool,
}

/// Fetch one ticket's indexable projection, `Ok(None)` when absent.
/// Deliberately NOT the full [`Ticket`] row mapping: migration post-hooks
/// (the v2 FTS backfill) run while older schema levels are still applying,
/// so a whole-row SELECT here would break the moment a later migration
/// adds a column (TCK-0041's `priority` did exactly that). This projection
/// is the stable indexing contract — id, title, description, spec,
/// deleted_at, and at [`Level::Current`] the report — and new columns can't
/// break it.
fn doc_in_tx(conn: &Connection, id: &str, level: Level) -> Result<Option<IndexedDoc>, TicketError> {
    match conn.query_row(
        if level == Level::Current {
            "SELECT id, title, description, spec, deleted_at, report FROM tickets WHERE id = ?1"
        } else {
            "SELECT id, title, description, spec, deleted_at, '' FROM tickets WHERE id = ?1"
        },
        params![id],
        |row| {
            Ok(IndexedDoc {
                id: row.get(0)?,
                title: row.get(1)?,
                description: row.get(2)?,
                spec: row.get(3)?,
                deleted: row.get::<_, Option<String>>(4)?.is_some(),
                report: row.get(5)?,
            })
        },
    ) {
        Ok(doc) => Ok(Some(doc)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(other) => Err(other.into()),
    }
}

/// How the live index differs from what the store's helpers would write
/// (see [`Store::fts_consistency`]). Consistent = every field empty or zero.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FtsConsistency {
    /// `fts` rows with no `fts_rows` owner.
    pub unmapped: i64,
    /// `fts_rows` entries with no `fts` row.
    pub dangling: i64,
    /// Expected rows the index lacks (multiset difference, sorted).
    pub missing: Vec<FtsRow>,
    /// Index rows nothing expects (multiset difference, sorted).
    pub extra: Vec<FtsRow>,
}

impl FtsConsistency {
    pub fn is_consistent(&self) -> bool {
        self.unmapped == 0 && self.dangling == 0 && self.missing.is_empty() && self.extra.is_empty()
    }
}

/// Compare the live index (schema 18+) with the rows a rebuild would write,
/// computed in memory through the same [`doc_in_tx`] / [`rows_for_ticket`]
/// path [`reindex_in_tx`] uses; writes nothing. The schema migration matrix
/// (TCK-zx2w) calls it on a bare connection; everything else goes through
/// [`Store::fts_consistency`].
pub(super) fn consistency(conn: &Connection) -> Result<FtsConsistency, TicketError> {
    let count =
        |sql: &str| -> Result<i64, TicketError> { Ok(conn.query_row(sql, (), |row| row.get(0))?) };
    let unmapped = count(
        "SELECT COUNT(*) FROM fts f WHERE NOT EXISTS \
         (SELECT 1 FROM fts_rows m WHERE m.fts_rowid = f.rowid AND m.ticket_id = f.ticket_id)",
    )?;
    let dangling = count(
        "SELECT COUNT(*) FROM fts_rows m WHERE NOT EXISTS \
         (SELECT 1 FROM fts f WHERE f.rowid = m.fts_rowid)",
    )?;
    let mut live = conn
        .prepare("SELECT ticket_id, source, body FROM fts")?
        .query_map((), map_fts_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let ids = conn
        .prepare("SELECT id FROM tickets WHERE deleted_at IS NULL ORDER BY id")?
        .query_map((), |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut expected = Vec::new();
    for id in &ids {
        if let Some(doc) = doc_in_tx(conn, id, Level::Current)? {
            for (source, body) in rows_for_ticket(conn, &doc)? {
                expected.push(FtsRow {
                    ticket_id: doc.id.clone(),
                    source: source.to_string(),
                    body,
                });
            }
        }
    }
    live.sort();
    expected.sort();
    let (missing, extra) = multiset_diff(&expected, &live);
    Ok(FtsConsistency {
        unmapped,
        dangling,
        missing,
        extra,
    })
}

/// `(left − right, right − left)` of two sorted multisets.
fn multiset_diff(left: &[FtsRow], right: &[FtsRow]) -> (Vec<FtsRow>, Vec<FtsRow>) {
    let (mut only_left, mut only_right) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        match left[i].cmp(&right[j]) {
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => {
                only_left.push(left[i].clone());
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                only_right.push(right[j].clone());
                j += 1;
            }
        }
    }
    only_left.extend_from_slice(&left[i..]);
    only_right.extend_from_slice(&right[j..]);
    (only_left, only_right)
}

impl Store {
    /// The FTS consistency check (see [`consistency`]) for tests: the live
    /// index against an in-memory rebuild, plus the `fts_rows` owner map.
    /// The caller runs it with no transaction open; its reads see one
    /// snapshot. The integration suites assert it through
    /// `tests/common/fts.rs` (TCK-4c29).
    #[doc(hidden)]
    pub fn fts_consistency(&self) -> Result<FtsConsistency, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN DEFERRED", ())?;
        let result = consistency(conn);
        // A read: it never carries the deferred `mirror_meta` queue.
        let _ = conn.execute(if result.is_ok() { "COMMIT" } else { "ROLLBACK" }, ());
        result
    }

    /// Rebuild the whole index from scratch in ONE transaction (the
    /// `sync --reindex` repair hammer): every existing row is deleted, then
    /// every non-deleted ticket re-indexed through the shared helper — a
    /// crash mid-rebuild leaves the old index intact. Returns the number of
    /// tickets indexed. Idempotent by construction.
    pub fn rebuild_fts(&self) -> Result<usize, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            conn.execute("DELETE FROM fts", ())?;
            conn.execute("DELETE FROM fts_rows", ())?;
            let mut stmt =
                conn.prepare("SELECT id FROM tickets WHERE deleted_at IS NULL ORDER BY id")?;
            let ids = stmt
                .query_map((), |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for id in &ids {
                reindex_ticket_in_tx(conn, id)?;
            }
            Ok(ids.len())
        })();
        self.finish_tx(result)
    }

    /// Run one FTS5 MATCH query over the index, optionally restricted to
    /// `sources` (an empty slice = every source). Rows come back ordered by
    /// the title-boosted bm25 score with (ticket, source) tiebreakers, so
    /// the caller's group-by-ticket keeps the best hit first and the output
    /// is deterministic. A malformed query is [`ErrorKind::Invalid`] with
    /// the sqlite message (exit 1, never a panic); anything else stays a
    /// storage error.
    pub fn search_fts(&self, query: &str, sources: &[&str]) -> Result<Vec<FtsHit>, TicketError> {
        let mut values: Vec<SqlValue> = vec![SqlValue::Text(query.to_string())];
        let mut sql = String::from(
            "SELECT ticket_id, source, snippet(fts, 2, '«', '»', '…', 24), \
             CASE source WHEN 'title' THEN 5.0 ELSE 1.0 END * bm25(fts) AS score \
             FROM fts WHERE fts MATCH ?1",
        );
        if !sources.is_empty() {
            let placeholders = sources
                .iter()
                .map(|source| {
                    values.push(SqlValue::Text((*source).to_string()));
                    format!("?{}", values.len())
                })
                .collect::<Vec<_>>()
                .join(", ");
            sql.push_str(&format!(" AND source IN ({placeholders})"));
        }
        sql.push_str(" ORDER BY score, ticket_id, source");
        let conn = &self.conn;
        let map_err = |err: rusqlite::Error| -> TicketError {
            // The only user-controlled input on this path is the MATCH
            // string; sqlite's generic SQLITE_ERROR (extended code 1) from
            // an fts5 query is a syntax/unknown-column mistake in it.
            if let rusqlite::Error::SqliteFailure(ffi, Some(message)) = &err {
                if ffi.extended_code == 1 {
                    return TicketError::new(
                        ErrorKind::Invalid,
                        format!("invalid search query: {message}"),
                    )
                    .with_details(serde_json::json!({ "query": query }));
                }
            }
            err.into()
        };
        let mut stmt = conn.prepare(&sql).map_err(map_err)?;
        let hits = stmt
            .query_map(rusqlite::params_from_iter(values.iter()), map_hit)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(map_err)?;
        Ok(hits)
    }

    /// The `limit` best rows of one MATCH query over every source, best
    /// first. Only those get a snippet: an OR of common words matches much of
    /// the index. `query` must be well formed.
    pub fn search_fts_top(&self, query: &str, limit: usize) -> Result<Vec<FtsHit>, TicketError> {
        const SCORE: &str = "CASE source WHEN 'title' THEN 5.0 ELSE 1.0 END * bm25(fts)";
        let mut stmt = self.conn.prepare(&format!(
            "SELECT ticket_id, source, snippet(fts, 2, '«', '»', '…', 24), {SCORE} AS score \
             FROM fts WHERE fts MATCH ?1 AND rowid IN (\
               SELECT rowid FROM fts WHERE fts MATCH ?1 ORDER BY {SCORE}, rowid LIMIT ?2) \
             ORDER BY score, ticket_id, source"
        ))?;
        let hits = stmt
            .query_map(
                rusqlite::params![query, i64::try_from(limit).unwrap_or(i64::MAX)],
                map_hit,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(hits)
    }

    /// Every index row in content-canonical order (ticket, source, body) —
    /// the dump the maintenance property and reindex-equivalence tests
    /// compare. Ordering by body (not rowid) makes the dump independent of
    /// insertion order, so an incremental index and a rebuilt one dump
    /// byte-identically.
    pub fn fts_rows(&self) -> Result<Vec<FtsRow>, TicketError> {
        let conn = &self.conn;
        let mut stmt = conn
            .prepare("SELECT ticket_id, source, body FROM fts ORDER BY ticket_id, source, body")?;
        let rows = stmt
            .query_map((), map_fts_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// Map one search-hit row.
fn map_hit(row: &Row<'_>) -> rusqlite::Result<FtsHit> {
    Ok(FtsHit {
        ticket_id: row.get(0)?,
        source: row.get(1)?,
        snippet: row.get(2)?,
        score: row.get(3)?,
    })
}

/// Map one raw index row.
fn map_fts_row(row: &Row<'_>) -> rusqlite::Result<FtsRow> {
    Ok(FtsRow {
        ticket_id: row.get(0)?,
        source: row.get(1)?,
        body: row.get(2)?,
    })
}

#[cfg(test)]
mod tests {
    //! [`consistency`] itself (TCK-4c29): a store written only through the
    //! product paths is consistent (so the oracle chunks exactly like the
    //! live index), and each kind of raw corruption shows up in the field
    //! that names it.

    use rusqlite::params;
    use tempfile::{tempdir, TempDir};

    use super::{FtsConsistency, FtsRow};
    use crate::comments::Anchor;
    use crate::model::TicketStatus;
    use crate::store::{ContentTarget, NewAsset, NewQuestion, NewTicket, Store};

    /// A store with every indexed source on one ticket (title, two desc
    /// chunks, spec, a comment, a question, a captioned asset) and a
    /// soft-deleted second ticket. Returns the live ticket's id.
    fn populated() -> (TempDir, Store, String) {
        let tmp = tempdir().expect("tempdir");
        let store = Store::open(tmp.path()).expect("open").with_id_seed(7);
        let new = |title: &str| NewTicket {
            title: title.to_string(),
            status: TicketStatus::Todo,
            theme: None,
            release: None,
        };
        let live = store
            .create_ticket("TCK", new("Live ticket"))
            .expect("live")
            .id;
        store
            .set_ticket_content(&live, ContentTarget::Desc, "First para.\n\nSecond para.\n")
            .expect("desc");
        store
            .set_ticket_content(&live, ContentTarget::Spec, "Spec body.\n")
            .expect("spec");
        store
            .add_comment(
                &live,
                ContentTarget::Desc,
                Anchor::parse("L1-C1").expect("from"),
                Anchor::parse("L1-C5").expect("to"),
                None,
                "a comment",
            )
            .expect("comment");
        store
            .add_questions(
                &live,
                &[NewQuestion {
                    body: crate::discussion::QuestionBody::plain(
                        "Which way?".to_string(),
                        vec!["left".to_string()],
                    ),
                }],
            )
            .expect("question");
        store
            .add_asset(
                &live,
                NewAsset {
                    filename: "shot.png".to_string(),
                    mime: "image/png".to_string(),
                    size: 3,
                    sha256: "0".repeat(64),
                    caption: Some("a screenshot".to_string()),
                },
            )
            .expect("asset");
        let gone = store
            .create_ticket("TCK", new("Gone ticket"))
            .expect("gone")
            .id;
        store
            .set_ticket_content(&gone, ContentTarget::Desc, "Deleted words.\n")
            .expect("gone desc");
        store.soft_delete_ticket(&gone).expect("delete");
        (tmp, store, live)
    }

    fn check(store: &Store) -> FtsConsistency {
        store.fts_consistency().expect("consistency")
    }

    #[test]
    fn product_writes_leave_a_consistent_index() {
        let (_tmp, store, live) = populated();
        let report = check(&store);
        assert!(report.is_consistent(), "{report:?}");
        // Every source is present (the oracle saw them all, not nothing),
        // and the soft-deleted ticket has no rows.
        let rows = store.fts_rows().expect("rows");
        let sources: Vec<&str> = rows.iter().map(|row| row.source.as_str()).collect();
        for source in ["title", "desc", "spec", "comment", "question", "asset"] {
            assert!(sources.contains(&source), "{source} in {sources:?}");
        }
        assert!(rows.iter().all(|row| row.ticket_id == live), "{rows:?}");
    }

    #[test]
    fn a_deleted_row_is_missing_and_its_map_entry_dangles() {
        let (_tmp, store, live) = populated();
        store
            .conn()
            .execute(
                "DELETE FROM fts WHERE ticket_id = ?1 AND source = 'spec'",
                params![live],
            )
            .expect("raw delete");
        let report = check(&store);
        assert_eq!(
            report.missing,
            vec![FtsRow {
                ticket_id: live,
                source: "spec".to_string(),
                body: "Spec body.".to_string(),
            }]
        );
        assert!(report.extra.is_empty(), "{report:?}");
        assert_eq!((report.unmapped, report.dangling), (0, 1));
        assert!(!report.is_consistent());
    }

    #[test]
    fn a_raw_insert_is_extra_and_unmapped() {
        let (_tmp, store, live) = populated();
        store
            .conn()
            .execute(
                "INSERT INTO fts (ticket_id, source, body) VALUES (?1, 'desc', 'stray')",
                params![live],
            )
            .expect("raw insert");
        let report = check(&store);
        assert_eq!(
            report.extra,
            vec![FtsRow {
                ticket_id: live,
                source: "desc".to_string(),
                body: "stray".to_string(),
            }]
        );
        assert!(report.missing.is_empty(), "{report:?}");
        assert_eq!((report.unmapped, report.dangling), (1, 0));
    }

    /// A duplicate of an expected row is still extra (multiset, not set).
    #[test]
    fn a_duplicated_row_is_extra() {
        let (_tmp, store, live) = populated();
        store
            .conn()
            .execute(
                "INSERT INTO fts (ticket_id, source, body) VALUES (?1, 'title', 'Live ticket')",
                params![live],
            )
            .expect("raw duplicate");
        let report = check(&store);
        assert_eq!(report.extra.len(), 1, "{report:?}");
        assert!(report.missing.is_empty(), "{report:?}");
    }

    #[test]
    fn a_wiped_index_leaves_every_map_entry_dangling() {
        let (_tmp, store, _live) = populated();
        let rows = store.fts_rows().expect("rows").len() as i64;
        store.conn().execute("DELETE FROM fts", ()).expect("wipe");
        let report = check(&store);
        assert_eq!(report.dangling, rows);
        assert_eq!(report.missing.len() as i64, rows);
        assert_eq!((report.unmapped, report.extra.len()), (0, 0));
        store.rebuild_fts().expect("rebuild");
        assert!(check(&store).is_consistent());
    }

    /// Rows for a soft-deleted ticket are extra: deleted tickets expect none.
    #[test]
    fn rows_of_a_deleted_ticket_are_extra() {
        let (_tmp, store, _live) = populated();
        let gone: String = store
            .conn()
            .query_row(
                "SELECT id FROM tickets WHERE deleted_at IS NOT NULL",
                (),
                |row| row.get(0),
            )
            .expect("gone id");
        store
            .conn()
            .execute(
                "INSERT INTO fts (ticket_id, source, body) VALUES (?1, 'title', 'Gone ticket')",
                params![gone],
            )
            .expect("raw insert");
        let report = check(&store);
        assert_eq!(report.extra.len(), 1, "{report:?}");
        assert_eq!(report.extra[0].ticket_id, gone);
    }
}
