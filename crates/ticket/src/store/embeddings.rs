//! Embedding-vector storage (TCK-0029, SPEC §2.1) — the persistence half
//! of the optional `embeddings` feature. Compiled only under
//! `--features embeddings`.
//!
//! **Logged deviation from the migration convention** (journal Run 1): the
//! tables are created LAZILY — `CREATE TABLE IF NOT EXISTS` on the first
//! `ticket index build` — not as a v3 schema migration. A migration step
//! runs in EVERY build (feature-off binaries apply migrations too), which
//! would create embedding tables in databases that can never use them;
//! the lazy path confines the DDL to feature-on builds that actually
//! touch the index. `PRAGMA user_version` is therefore unchanged (2), and
//! `index status` treats a missing table as an empty index.
//!
//! GATE-3 constraint (this ticket's brief): the ONLY tables this module
//! writes are `embeddings` and `embeddings_state` — never
//! `tickets.modified_at`/`revision`, never `mirror_state`, never mirror
//! files, never SSE events. The index is a pure derived cache.
//!
//! Layout: chunk rows live in `embeddings` keyed `(ticket, source,
//! chunk_idx)`; the per-ticket bookkeeping (`embedded_revision`, the
//! pipeline identity, dims) lives in `embeddings_state`. Both reference
//! `tickets(id)` `ON DELETE CASCADE`, so a hard purge drops the vectors
//! with the row; SOFT deletes do not cascade and `index build` removes
//! them in its incremental pass (deleted tickets are not live).

use std::path::Path;

use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

use crate::consts::{STORAGE_SCHEMA_VERSION, TICKET_DB_FILE, TICKET_DIR_NAME};
use crate::error::{ErrorKind, TicketError};

use super::{schema, Store};

/// The lazy DDL (see the module docs for why this is not a migration).
/// `IF NOT EXISTS` keeps it idempotent; the CHECK matches the spec's
/// chunk-source enum (`title`/`desc`/`spec` — same spellings as the FTS
/// sources; comments and questions are not embedded in TCK-0029).
const EMBEDDINGS_DDL: &str = "
CREATE TABLE IF NOT EXISTS embeddings (
  ticket TEXT NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
  source TEXT NOT NULL CHECK (source IN ('title','desc','spec')),
  chunk_idx INTEGER NOT NULL,
  text TEXT NOT NULL,
  text_hash TEXT NOT NULL,         -- full sha256 hex of the chunk text
  vec BLOB NOT NULL,               -- f32 little-endian, model dim × 4 bytes
  PRIMARY KEY (ticket, source, chunk_idx)
);
CREATE TABLE IF NOT EXISTS embeddings_state (
  ticket TEXT PRIMARY KEY REFERENCES tickets(id) ON DELETE CASCADE,
  embedded_revision TEXT NOT NULL, -- tickets.revision at embed time
  model_sha TEXT NOT NULL,         -- pipeline identity (model sha + chunk rules, TCK-0074); a pin or rule change re-embeds
  dims INTEGER NOT NULL,           -- measured from the model, never hardcoded
  embedded_at TEXT NOT NULL
);
";

/// One chunk row to write for a ticket (inputs to
/// [`Store::replace_ticket_embeddings`]).
#[derive(Debug, Clone)]
pub struct NewEmbeddingChunk<'a> {
    pub source: &'a str,
    pub chunk_idx: i64,
    pub text: &'a str,
    pub text_hash: &'a str,
    /// f32-LE encoded vector bytes.
    pub vec: &'a [u8],
}

/// One `embeddings_state` row (the per-ticket embed bookkeeping).
/// `model_sha` carries the PIPELINE identity — sha256 over the model
/// sha and the chunk-rules version (TCK-0074) — not the bare model pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbedStateRow {
    pub ticket: String,
    pub embedded_revision: String,
    pub model_sha: String,
    pub dims: i64,
}

/// Chunk-count aggregates for `ticket index status`. Zeroed when the
/// table does not exist yet (a fresh database has no index).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EmbeddingCounts {
    pub total: i64,
    pub title: i64,
    pub desc: i64,
    pub spec: i64,
}

/// One stored chunk row, vector bytes still encoded (the dump the
/// feature-on tests compare for incremental ≡ full-rebuild equivalence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddingRow {
    pub ticket: String,
    pub source: String,
    pub chunk_idx: i64,
    pub text: String,
    pub text_hash: String,
    pub vec: Vec<u8>,
}

/// One ticket's new index rows ([`Store::refresh_embeddings`]).
#[derive(Debug)]
pub struct NewTicketEmbedding<'a> {
    pub ticket: &'a str,
    /// The revision the chunks were cut from.
    pub revision: &'a str,
    pub chunks: Vec<NewEmbeddingChunk<'a>>,
}

/// One ticket's stored chunks: `(text, vector bytes)` each.
pub type StoredVectors = Vec<(String, Vec<u8>)>;

/// Map one `embeddings` row (column order: ticket, source, chunk_idx,
/// text, text_hash, vec — shared by every read path).
fn map_embedding_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<EmbeddingRow> {
    Ok(EmbeddingRow {
        ticket: row.get(0)?,
        source: row.get(1)?,
        chunk_idx: row.get(2)?,
        text: row.get(3)?,
        text_hash: row.get(4)?,
        vec: row.get(5)?,
    })
}

/// Drop a ticket's chunks and state row. Returns the chunks dropped.
fn delete_rows(conn: &Connection, ticket: &str) -> Result<usize, TicketError> {
    let removed = conn.execute("DELETE FROM embeddings WHERE ticket = ?1", params![ticket])?;
    conn.execute(
        "DELETE FROM embeddings_state WHERE ticket = ?1",
        params![ticket],
    )?;
    Ok(removed)
}

/// A ticket's rows, whole: what was there goes.
fn write_rows(
    conn: &Connection,
    ticket: &str,
    embedded_revision: &str,
    pipeline_identity: &str,
    dims: usize,
    chunks: &[NewEmbeddingChunk<'_>],
) -> Result<usize, TicketError> {
    delete_rows(conn, ticket)?;
    for chunk in chunks {
        conn.execute(
            "INSERT INTO embeddings (ticket, source, chunk_idx, text, text_hash, vec) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                ticket,
                chunk.source,
                chunk.chunk_idx,
                chunk.text,
                chunk.text_hash,
                chunk.vec
            ],
        )?;
    }
    conn.execute(
        "INSERT INTO embeddings_state (ticket, embedded_revision, model_sha, dims, \
         embedded_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            ticket,
            embedded_revision,
            pipeline_identity,
            dims as i64,
            crate::clock::now_utc()
        ],
    )?;
    Ok(chunks.len())
}

/// Do the `embeddings`/`embeddings_state` tables exist yet? (`index
/// status` renders an empty index instead of erroring on a fresh
/// database.)
fn tables_exist(conn: &Connection) -> Result<bool, TicketError> {
    let present: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' \
         AND name IN ('embeddings', 'embeddings_state')",
        (),
        |row| row.get(0),
    )?;
    Ok(present == 2)
}

impl Store {
    /// Create the embedding tables if they do not exist (the lazy,
    /// feature-gated counterpart of a migration — see the module docs).
    /// Idempotent; called by `ticket index build` and the server's indexer
    /// before their first write.
    pub fn ensure_embeddings_tables(&self) -> Result<(), TicketError> {
        self.conn.execute_batch(EMBEDDINGS_DDL)?;
        Ok(())
    }

    /// Every state row (empty when the table does not exist). Order is
    /// `ticket` ascending, so dumps are deterministic.
    pub fn embedding_state_rows(&self) -> Result<Vec<EmbedStateRow>, TicketError> {
        if !tables_exist(&self.conn)? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT ticket, embedded_revision, model_sha, dims FROM embeddings_state \
             ORDER BY ticket",
        )?;
        let rows = stmt
            .query_map((), |row| {
                Ok(EmbedStateRow {
                    ticket: row.get(0)?,
                    embedded_revision: row.get(1)?,
                    model_sha: row.get(2)?,
                    dims: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Chunk counts by source (zeroed when the table does not exist).
    pub fn embedding_chunk_counts(&self) -> Result<EmbeddingCounts, TicketError> {
        if !tables_exist(&self.conn)? {
            return Ok(EmbeddingCounts::default());
        }
        let counts = self.conn.query_row(
            "SELECT \
               COUNT(*), \
               COALESCE(SUM(source = 'title'), 0), \
               COALESCE(SUM(source = 'desc'), 0), \
               COALESCE(SUM(source = 'spec'), 0) \
             FROM embeddings",
            (),
            |row| {
                Ok(EmbeddingCounts {
                    total: row.get(0)?,
                    title: row.get(1)?,
                    desc: row.get(2)?,
                    spec: row.get(3)?,
                })
            },
        )?;
        Ok(counts)
    }

    /// Replace one ticket's index presence atomically: existing chunks
    /// and state row are deleted, then the new chunks and state row are
    /// inserted in ONE transaction (a crash mid-build leaves the previous
    /// ticket state intact; the build resumes on the next run because
    /// `embedded_revision` only moves on success). Returns the number of
    /// chunk rows written. `pipeline_identity` is the staleness key
    /// stored in `embeddings_state.model_sha`
    /// ([`crate::embed::model::ModelSpec::pipeline_identity`]).
    pub fn replace_ticket_embeddings(
        &self,
        ticket: &str,
        embedded_revision: &str,
        pipeline_identity: &str,
        dims: usize,
        chunks: &[NewEmbeddingChunk<'_>],
    ) -> Result<usize, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = write_rows(
            conn,
            ticket,
            embedded_revision,
            pipeline_identity,
            dims,
            chunks,
        );
        self.finish_tx(result)
    }

    /// Drop one ticket's chunks and state row (soft-deleted or otherwise
    /// no-longer-live tickets; the purge path cascades via FK instead).
    /// Returns the number of chunk rows removed. Idempotent.
    pub fn remove_ticket_embeddings(&self, ticket: &str) -> Result<usize, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = delete_rows(conn, ticket);
        self.finish_tx(result)
    }

    /// Every chunk row in deterministic `(ticket, source, chunk_idx)`
    /// order — the dump the feature-on tests compare (incremental build ≡
    /// forced rebuild, bit-identical vectors for unchanged text).
    pub fn embedding_rows(&self) -> Result<Vec<EmbeddingRow>, TicketError> {
        if !tables_exist(&self.conn)? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT ticket, source, chunk_idx, text, text_hash, vec FROM embeddings \
             ORDER BY ticket, source, chunk_idx",
        )?;
        let rows = stmt
            .query_map((), map_embedding_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// One ticket's stored chunk rows in `(source, chunk_idx)` order —
    /// the query-time target vectors for `ticket similar` (TCK-0030).
    /// Empty when the ticket was never embedded (or the table does not
    /// exist). Self-exclusion is structural in the caller: the target's
    /// own rows are fetched here and every other ticket's via
    /// [`Store::live_embedding_chunks_excluding`].
    pub fn embedding_chunks_of(&self, ticket: &str) -> Result<Vec<EmbeddingRow>, TicketError> {
        if !tables_exist(&self.conn)? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT ticket, source, chunk_idx, text, text_hash, vec FROM embeddings \
             WHERE ticket = ?1 ORDER BY source, chunk_idx",
        )?;
        let rows = stmt
            .query_map(params![ticket], map_embedding_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Chunk rows of every LIVE ticket except `exclude`, ordered
    /// `(ticket, source, chunk_idx)` — the candidate set `ticket
    /// similar` scores. **The JOIN is the live-filter knife-edge**
    /// (TCK-0030 journal): chunks are removed only at BUILD time and
    /// deletes never trigger builds, so a ticket soft-deleted after the
    /// last build still HAS chunk rows — this query's `deleted_at IS
    /// NULL` join is what keeps them from ever scoring.
    pub fn live_embedding_chunks_excluding(
        &self,
        exclude: &str,
    ) -> Result<Vec<EmbeddingRow>, TicketError> {
        if !tables_exist(&self.conn)? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT e.ticket, e.source, e.chunk_idx, e.text, e.text_hash, e.vec \
             FROM embeddings e \
             JOIN tickets t ON t.id = e.ticket \
             WHERE t.deleted_at IS NULL AND e.ticket != ?1 \
             ORDER BY e.ticket, e.source, e.chunk_idx",
        )?;
        let rows = stmt
            .query_map(params![exclude], map_embedding_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Tickets that still HAVE chunk rows but are no longer live
    /// (soft-deleted between builds) — the orphan set `index build`
    /// cleans up and `index status` reports.
    pub fn orphaned_embedding_tickets(&self) -> Result<Vec<String>, TicketError> {
        if !tables_exist(&self.conn)? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT e.ticket FROM embeddings e \
             LEFT JOIN tickets t ON t.id = e.ticket \
             WHERE t.id IS NULL OR t.deleted_at IS NOT NULL ORDER BY e.ticket",
        )?;
        let rows = stmt
            .query_map((), |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Open an EXISTING database that is at this build's schema, to write
    /// its index (TCK-1qaa): nothing is created and nothing is migrated.
    /// `None` for any other schema, or no database at all.
    pub fn open_for_indexing(project_root: &Path) -> Result<Option<Store>, TicketError> {
        let path = project_root.join(TICKET_DIR_NAME).join(TICKET_DB_FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::from_millis(5000))?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        if schema::user_version(&conn)? != STORAGE_SCHEMA_VERSION {
            return Ok(None);
        }
        Ok(Some(Store::over(conn)))
    }

    /// The live tickets whose index rows are missing, of another revision
    /// or of another pipeline, by id.
    pub fn stale_embedding_tickets(
        &self,
        pipeline_identity: &str,
    ) -> Result<Vec<String>, TicketError> {
        let sql = if tables_exist(&self.conn)? {
            "SELECT t.id FROM tickets t LEFT JOIN embeddings_state s ON s.ticket = t.id \
             WHERE t.deleted_at IS NULL AND (s.ticket IS NULL \
               OR s.embedded_revision != t.revision OR s.model_sha != ?1) ORDER BY t.id"
        } else {
            "SELECT id FROM tickets WHERE deleted_at IS NULL AND ?1 IS NOT NULL ORDER BY id"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt
            .query_map(params![pipeline_identity], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// One ticket's stored chunks, when they are of this pipeline: their
    /// vectors are what embedding the same texts again would give.
    pub fn stored_vectors(
        &self,
        ticket: &str,
        pipeline_identity: &str,
    ) -> Result<StoredVectors, TicketError> {
        if !tables_exist(&self.conn)? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT e.text, e.vec FROM embeddings e \
             JOIN embeddings_state s ON s.ticket = e.ticket \
             WHERE e.ticket = ?1 AND s.model_sha = ?2",
        )?;
        let rows = stmt
            .query_map(params![ticket, pipeline_identity], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The chunk vectors of every live ticket under this pipeline, ordered
    /// by ticket: what a query's vector is compared with.
    pub fn live_embedding_vectors(
        &self,
        pipeline_identity: &str,
    ) -> Result<Vec<(String, Vec<u8>)>, TicketError> {
        if !tables_exist(&self.conn)? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT e.ticket, e.vec FROM embeddings e \
             JOIN embeddings_state s ON s.ticket = e.ticket \
             JOIN tickets t ON t.id = e.ticket \
             WHERE t.deleted_at IS NULL AND s.model_sha = ?1 \
             ORDER BY e.ticket, e.source, e.chunk_idx",
        )?;
        let rows = stmt
            .query_map(params![pipeline_identity], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Write a batch of tickets' rows in one transaction, dropping those of
    /// `gone`. A ticket that is no longer live at the revision it was
    /// embedded from is left alone: whoever moved it is ahead of us. Returns
    /// the tickets written.
    pub fn refresh_embeddings(
        &self,
        pipeline_identity: &str,
        dims: usize,
        batch: &[NewTicketEmbedding<'_>],
        gone: &[String],
    ) -> Result<usize, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let live_revision = |ticket: &str| {
                conn.query_row(
                    "SELECT revision FROM tickets WHERE id = ?1 AND deleted_at IS NULL",
                    params![ticket],
                    |row| row.get::<_, String>(0),
                )
                .optional()
            };
            for ticket in gone {
                if live_revision(ticket)?.is_none() {
                    delete_rows(conn, ticket)?;
                }
            }
            let mut written = 0;
            for entry in batch {
                if live_revision(entry.ticket)?.as_deref() != Some(entry.revision) {
                    continue;
                }
                write_rows(
                    conn,
                    entry.ticket,
                    entry.revision,
                    pipeline_identity,
                    dims,
                    &entry.chunks,
                )?;
                written += 1;
            }
            Ok(written)
        })();
        self.finish_tx(result)
    }
}

/// Decode an f32-LE vector BLOB into floats (query-time helper for
/// TCK-0030; kept next to the writer so encode/decode cannot drift).
pub fn decode_vec(blob: &[u8]) -> Result<Vec<f32>, TicketError> {
    if !blob.len().is_multiple_of(4) {
        return Err(TicketError::new(
            ErrorKind::Storage,
            format!(
                "corrupt embedding blob: {} bytes is not a multiple of 4 (f32-LE)",
                blob.len()
            ),
        ));
    }
    Ok(blob
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect())
}

/// Encode floats as the f32-LE BLOB the table stores.
pub fn encode_vec(vector: &[f32]) -> Vec<u8> {
    vector
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vec_roundtrip_is_lossless() {
        let floats = vec![0.25f32, -1.5, 3.0e-7, 42.0];
        let blob = encode_vec(&floats);
        assert_eq!(blob.len(), floats.len() * 4);
        assert_eq!(decode_vec(&blob).unwrap(), floats);
    }

    #[test]
    fn decode_rejects_truncated_blobs() {
        assert!(decode_vec(&[1, 2, 3]).is_err());
    }
}
