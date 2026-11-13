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

use rusqlite::params;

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
