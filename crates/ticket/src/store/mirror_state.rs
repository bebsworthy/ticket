//! `mirror_state` bookkeeping (SPEC §5.2.1 step 1, TCK-0010): the content
//! hash of every generated mirror file, recorded **right after** the file
//! lands on disk. Rows are keyed by the file path relative to the project
//! root (`docs/tasks/TCK-0042-…/ticket.md` — the schema v1 comment).
//!
//! Lifetime: [`Store::mirror_record`] upserts after each atomic write;
//! [`Store::mirror_delete_prefix`] removes a ticket's rows when its
//! directory is renamed (paths moved) or purged (dir removed); and since
//! TCK-0011 the pre-write drift guard and the `ticket sync` audit read
//! the hashes back through [`Store::mirror_states_with_prefix`] /
//! [`Store::mirror_states`] before trusting a mirror file (SPEC §5.2.1
//! steps 1–2).
//!
//! Prefix matching uses `substr(path, 1, length(?)) = ?`, not `LIKE`:
//! paths contain `_` (slug words), which is a single-character wildcard
//! in `LIKE` patterns — a `LIKE '…TCK_0001…'` would false-positive.

use std::collections::HashMap;

use rusqlite::{params, OptionalExtension};

use crate::consts::MIRROR_HISTORY_KEEP;
use crate::error::TicketError;
use crate::model::MirrorState;

use super::Store;

impl Store {
    /// Upsert one row (called after every atomic mirror write; the hash is
    /// [`crate::hashes::file_hash`] of the exact bytes written).
    pub fn mirror_record(
        &self,
        path: &str,
        hash: &str,
        generated_at: &str,
        ticket_revision: &str,
    ) -> Result<(), TicketError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO mirror_state (path, hash, generated_at, ticket_revision) \
             VALUES (?1, ?2, ?3, ?4)",
            params![path, hash, generated_at, ticket_revision],
        )?;
        Ok(())
    }

    /// Every row whose `path` starts with `prefix` (e.g.
    /// `docs/tasks/TCK-0001-`), path-ordered — how the mirror writer finds
    /// a ticket's current directory without trusting the filesystem alone.
    pub fn mirror_paths_with_prefix(&self, prefix: &str) -> Result<Vec<String>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT path FROM mirror_state WHERE substr(path, 1, length(?1)) = ?1 \
             ORDER BY path",
        )?;
        let paths = stmt
            .query_map(params![prefix], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(paths)
    }

    /// Delete every row whose `path` starts with `prefix`; returns how many
    /// went away (0 is normal — e.g. renaming a hand-era directory that was
    /// never registered).
    pub fn mirror_delete_prefix(&self, prefix: &str) -> Result<usize, TicketError> {
        let removed = self.conn.execute(
            "DELETE FROM mirror_state WHERE substr(path, 1, length(?1)) = ?1",
            params![prefix],
        )?;
        Ok(removed)
    }

    /// Delete the row for ONE exact path (TCK-0086: `asset remove` drops
    /// the removed file's record; a prefix delete with the full path is the
    /// same statement, but the dedicated spelling documents the intent).
    /// Returns whether a row went away.
    pub fn mirror_delete_path(&self, path: &str) -> Result<bool, TicketError> {
        let removed = self
            .conn
            .execute("DELETE FROM mirror_state WHERE path = ?1", params![path])?;
        Ok(removed > 0)
    }

    /// Re-point every row under `old_dir` at `new_dir` (TCK-0086): a ticket
    /// directory rename moves the whole directory — `assets/` children
    /// included — but the ordinary regeneration only re-records the three
    /// mirror files, so the asset rows must FOLLOW the rename instead of
    /// being dropped as stale (dropping them would misclassify every asset
    /// file as drifted on the next audit). Returns how many rows moved.
    pub fn mirror_rename_prefix(&self, old_dir: &str, new_dir: &str) -> Result<usize, TicketError> {
        let moved = self.conn.execute(
            "UPDATE mirror_state SET path = ?2 || substr(path, length(?1) + 1) \
             WHERE substr(path, 1, length(?1)) = ?1",
            params![old_dir, new_dir],
        )?;
        Ok(moved)
    }

    /// Every row whose `path` starts with `prefix`, path-ordered, hashes
    /// included — the drift guard's read surface (TCK-0011): regeneration
    /// and the `ticket sync` audit compare disk bytes against these hashes.
    pub fn mirror_states_with_prefix(&self, prefix: &str) -> Result<Vec<MirrorState>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT path, hash, generated_at, ticket_revision FROM mirror_state \
             WHERE substr(path, 1, length(?1)) = ?1 ORDER BY path",
        )?;
        let rows = stmt
            .query_map(params![prefix], |row| {
                Ok(MirrorState {
                    path: row.get("path")?,
                    hash: row.get("hash")?,
                    generated_at: row.get("generated_at")?,
                    ticket_revision: row.get("ticket_revision")?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The whole table, path-ordered — the audit surface for tests now and
    /// `ticket sync` later (TCK-0011).
    pub fn mirror_states(&self) -> Result<Vec<MirrorState>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT path, hash, generated_at, ticket_revision FROM mirror_state \
             ORDER BY path",
        )?;
        let rows = stmt
            .query_map((), |row| {
                Ok(MirrorState {
                    path: row.get("path")?,
                    hash: row.get("hash")?,
                    generated_at: row.get("generated_at")?,
                    ticket_revision: row.get("ticket_revision")?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// One earlier generation of a mirror file (TCK-0134, `mirror_history`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriorGeneration {
    pub hash: String,
    pub generated_at: String,
}

impl Store {
    /// Every `mirror_meta` key/value (TCK-0134) — a handful of rows, read
    /// in one query by the mutation pre-flight.
    pub fn mirror_meta_all(&self) -> Result<HashMap<String, String>, TicketError> {
        let mut stmt = self.conn.prepare("SELECT key, value FROM mirror_meta")?;
        let rows = stmt
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<HashMap<String, String>>>()?;
        Ok(rows)
    }

    /// One `mirror_meta` value.
    pub fn mirror_meta_get(&self, key: &str) -> Result<Option<String>, TicketError> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM mirror_meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Set several `mirror_meta` keys (a `None` value deletes the key) in
    /// one transaction.
    pub fn mirror_meta_set_many(
        &self,
        entries: &[(&str, Option<&str>)],
    ) -> Result<(), TicketError> {
        let tx = self.conn.unchecked_transaction()?;
        for (key, value) in entries {
            match value {
                Some(value) => tx.execute(
                    "INSERT OR REPLACE INTO mirror_meta (key, value) VALUES (?1, ?2)",
                    params![key, value],
                )?,
                None => tx.execute("DELETE FROM mirror_meta WHERE key = ?1", params![key])?,
            };
        }
        tx.commit()?;
        Ok(())
    }

    /// Set one `mirror_meta` key.
    pub fn mirror_meta_set(&self, key: &str, value: &str) -> Result<(), TicketError> {
        self.mirror_meta_set_many(&[(key, Some(value))])
    }

    /// Delete one `mirror_meta` key (absent is fine).
    pub fn mirror_meta_delete(&self, key: &str) -> Result<(), TicketError> {
        self.mirror_meta_set_many(&[(key, None)])
    }

    /// Record one generation of `ticket`'s mirror file `name` (upsert —
    /// a repeated hash becomes the newest), then keep only the newest
    /// [`MIRROR_HISTORY_KEEP`] per `(ticket, name)`. Recency is the rowid:
    /// `INSERT OR REPLACE` re-inserts, so the latest write has the highest.
    pub fn mirror_history_record(
        &self,
        ticket: &str,
        name: &str,
        hash: &str,
        generated_at: &str,
    ) -> Result<(), TicketError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO mirror_history (ticket, name, hash, generated_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![ticket, name, hash, generated_at],
        )?;
        tx.execute(
            "DELETE FROM mirror_history WHERE ticket = ?1 AND name = ?2 AND rowid NOT IN \
             (SELECT rowid FROM mirror_history WHERE ticket = ?1 AND name = ?2 \
              ORDER BY rowid DESC LIMIT ?3)",
            params![ticket, name, MIRROR_HISTORY_KEEP as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The recorded generations of `ticket`'s `name`, newest first.
    pub fn mirror_history_prior(
        &self,
        ticket: &str,
        name: &str,
    ) -> Result<Vec<PriorGeneration>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT hash, generated_at FROM mirror_history WHERE ticket = ?1 AND name = ?2 \
             ORDER BY rowid DESC",
        )?;
        let rows = stmt
            .query_map(params![ticket, name], |row| {
                Ok(PriorGeneration {
                    hash: row.get(0)?,
                    generated_at: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The generation time of `hash` for `ticket`'s `name`, if recorded
    /// (one primary-key lookup — the pre-flight check pass's probe).
    pub fn mirror_history_find(
        &self,
        ticket: &str,
        name: &str,
        hash: &str,
    ) -> Result<Option<String>, TicketError> {
        Ok(self
            .conn
            .query_row(
                "SELECT generated_at FROM mirror_history \
                 WHERE ticket = ?1 AND name = ?2 AND hash = ?3",
                params![ticket, name, hash],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Forget every recorded generation of `ticket` (purge).
    pub fn mirror_history_delete_ticket(&self, ticket: &str) -> Result<(), TicketError> {
        self.conn.execute(
            "DELETE FROM mirror_history WHERE ticket = ?1",
            params![ticket],
        )?;
        Ok(())
    }
}

/// [`Store::mirror_rename_prefix`] inside the caller's transaction (the
/// TCK-0128 id migration moves every ticket's rows in its one
/// transaction).
pub(super) fn rename_prefix_tx(
    conn: &rusqlite::Connection,
    old_dir: &str,
    new_dir: &str,
) -> Result<usize, TicketError> {
    Ok(conn.execute(
        "UPDATE mirror_state SET path = ?2 || substr(path, length(?1) + 1) \
         WHERE substr(path, 1, length(?1)) = ?1",
        params![old_dir, new_dir],
    )?)
}
