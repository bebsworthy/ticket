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
//!
//! `substr` alone is not sargable, though: every prefix query scanned the
//! whole table, which made fresh-database adoption quadratic (TCK-stcf,
//! ADR 0003). Every prefix statement therefore leads with a half-open
//! range `path >= prefix AND path < upper` ([`prefix_upper_bound`]) that
//! SQLite serves from the `TEXT PRIMARY KEY` autoindex
//! (`sqlite_autoindex_mirror_state_1`; BINARY collation = byte order =
//! Rust `str` order). The `substr` predicate stays as the exactness belt —
//! cheap once the range has narrowed the rows. A prefix with no upper
//! bound (only `U+10FFFF` characters) falls back to `path >= prefix`.

use std::collections::HashMap;

use rusqlite::{params, OptionalExtension};

use crate::consts::MIRROR_HISTORY_KEEP;
use crate::error::TicketError;
use crate::model::MirrorState;

use super::Store;

/// The smallest string greater than every string that starts with
/// `prefix` (TCK-stcf), or `None` when there is none. Trailing chars that
/// cannot be incremented (`U+10FFFF`) are stripped, then the last char is
/// bumped to its next valid scalar value, skipping the surrogate gap.
/// Byte order of UTF-8 equals scalar order, so the bound is exact for
/// SQLite's BINARY collation.
fn prefix_upper_bound(prefix: &str) -> Option<String> {
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        let next = match last as u32 {
            0xD7FF => Some('\u{E000}'),
            code => char::from_u32(code + 1),
        };
        if let Some(next) = next {
            chars.push(next);
            return Some(chars.into_iter().collect());
        }
    }
    None
}

/// The `WHERE` clause matching every `path` that starts with `?1`, with
/// the upper bound in `?2` when `bounded` (see the module doc).
fn prefix_where(bounded: bool) -> &'static str {
    if bounded {
        "path >= ?1 AND path < ?2 AND substr(path, 1, length(?1)) = ?1"
    } else {
        "path >= ?1 AND substr(path, 1, length(?1)) = ?1"
    }
}

/// A prefix statement's SQL: `template` spells its `WHERE` clause `{W}`
/// and binds the prefix as `?1` (`?2` is the upper bound when `bounded`).
fn prefix_sql(template: &str, bounded: bool) -> String {
    template.replace("{W}", prefix_where(bounded))
}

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
        let upper = prefix_upper_bound(prefix);
        let mut stmt = self.conn.prepare_cached(&prefix_sql(
            "SELECT path FROM mirror_state WHERE {W} ORDER BY path",
            upper.is_some(),
        ))?;
        let paths = match &upper {
            Some(upper) => stmt
                .query_map(params![prefix, upper], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
            None => stmt
                .query_map(params![prefix], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        };
        Ok(paths)
    }

    /// Delete every row whose `path` starts with `prefix`; returns how many
    /// went away (0 is normal — e.g. renaming a hand-era directory that was
    /// never registered).
    pub fn mirror_delete_prefix(&self, prefix: &str) -> Result<usize, TicketError> {
        let upper = prefix_upper_bound(prefix);
        let sql = prefix_sql("DELETE FROM mirror_state WHERE {W}", upper.is_some());
        let removed = match &upper {
            Some(upper) => self.conn.execute(&sql, params![prefix, upper])?,
            None => self.conn.execute(&sql, params![prefix])?,
        };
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

    /// Re-point the row for ONE exact path (TCK-33rh: an asset rename moves
    /// its file). A row already at `new` goes: the file that moved there is
    /// what the path holds now. No row at `old` is fine — the reconcile
    /// records the file.
    pub fn mirror_move_path(&self, old: &str, new: &str) -> Result<(), TicketError> {
        if old != new {
            self.mirror_delete_path(new)?;
        }
        self.conn.execute(
            "UPDATE mirror_state SET path = ?2 WHERE path = ?1",
            params![old, new],
        )?;
        Ok(())
    }

    /// Re-point every row under `old_dir` at `new_dir` (TCK-0086): a ticket
    /// directory rename moves the whole directory — `assets/` children
    /// included — but the ordinary regeneration only re-records the three
    /// mirror files, so the asset rows must FOLLOW the rename instead of
    /// being dropped as stale (dropping them would misclassify every asset
    /// file as drifted on the next audit). Returns how many rows moved.
    pub fn mirror_rename_prefix(&self, old_dir: &str, new_dir: &str) -> Result<usize, TicketError> {
        rename_prefix_tx(&self.conn, old_dir, new_dir)
    }

    /// Every row whose `path` starts with `prefix`, path-ordered, hashes
    /// included — the drift guard's read surface (TCK-0011): regeneration
    /// and the `ticket sync` audit compare disk bytes against these hashes.
    pub fn mirror_states_with_prefix(&self, prefix: &str) -> Result<Vec<MirrorState>, TicketError> {
        let upper = prefix_upper_bound(prefix);
        let mut stmt = self.conn.prepare_cached(&prefix_sql(
            "SELECT path, hash, generated_at, ticket_revision FROM mirror_state \
             WHERE {W} ORDER BY path",
            upper.is_some(),
        ))?;
        let map = |row: &rusqlite::Row<'_>| {
            Ok(MirrorState {
                path: row.get("path")?,
                hash: row.get("hash")?,
                generated_at: row.get("generated_at")?,
                ticket_revision: row.get("ticket_revision")?,
            })
        };
        let rows = match &upper {
            Some(upper) => stmt
                .query_map(params![prefix, upper], map)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
            None => stmt
                .query_map(params![prefix], map)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        };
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

/// [`Store::mirror_history_record`]'s statements, inside the caller's
/// transaction.
fn history_record_in(
    conn: &rusqlite::Connection,
    ticket: &str,
    name: &str,
    hash: &str,
    generated_at: &str,
) -> Result<(), TicketError> {
    conn.execute(
        "INSERT OR REPLACE INTO mirror_history (ticket, name, hash, generated_at) \
         VALUES (?1, ?2, ?3, ?4)",
        params![ticket, name, hash, generated_at],
    )?;
    conn.execute(
        "DELETE FROM mirror_history WHERE ticket = ?1 AND name = ?2 AND rowid NOT IN \
         (SELECT rowid FROM mirror_history WHERE ticket = ?1 AND name = ?2 \
          ORDER BY rowid DESC LIMIT ?3)",
        params![ticket, name, MIRROR_HISTORY_KEEP as i64],
    )?;
    Ok(())
}

/// The bookkeeping of one written mirror file
/// ([`Store::mirror_record_generation`]).
#[derive(Debug)]
pub struct GenerationRecord<'a> {
    pub path: &'a str,
    pub hash: &'a str,
    pub generated_at: &'a str,
    pub ticket_revision: &'a str,
    /// `(ticket, file name)` when the file's generations are remembered.
    pub history: Option<(&'a str, &'a str)>,
    /// `(ticket, generated parent, generated lines)` for a `ticket.md`.
    pub ticket_md: Option<(&'a str, Option<&'a str>, crate::store::GeneratedLines)>,
}

/// One earlier generation of a mirror file (TCK-0134, `mirror_history`).
/// Upsert (`Some`) or delete (`None`) `mirror_meta` keys on `conn` — the
/// caller owns the transaction.
fn write_meta<'a>(
    conn: &rusqlite::Connection,
    entries: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> Result<(), TicketError> {
    for (key, value) in entries {
        match value {
            Some(value) => conn.execute(
                "INSERT OR REPLACE INTO mirror_meta (key, value) VALUES (?1, ?2)",
                params![key, value],
            )?,
            None => conn.execute("DELETE FROM mirror_meta WHERE key = ?1", params![key])?,
        };
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriorGeneration {
    pub hash: String,
    pub generated_at: String,
}

impl Store {
    /// Every `mirror_meta` key/value (TCK-0134) — a handful of rows, read
    /// in one query by the mutation pre-flight. Deferred entries
    /// ([`Store::mirror_meta_defer`]) are applied on top.
    pub fn mirror_meta_all(&self) -> Result<HashMap<String, String>, TicketError> {
        let mut stmt = self.conn.prepare("SELECT key, value FROM mirror_meta")?;
        let mut rows = stmt
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<HashMap<String, String>>>()?;
        for (key, value) in self.pending_meta.borrow().iter() {
            match value {
                Some(value) => rows.insert(key.clone(), value.clone()),
                None => rows.remove(key),
            };
        }
        Ok(rows)
    }

    /// One `mirror_meta` value (a deferred entry wins).
    pub fn mirror_meta_get(&self, key: &str) -> Result<Option<String>, TicketError> {
        if let Some((_, value)) = self
            .pending_meta
            .borrow()
            .iter()
            .rev()
            .find(|(pending, _)| pending == key)
        {
            return Ok(value.clone());
        }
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
        write_meta(&tx, entries.iter().map(|(key, value)| (*key, *value)))?;
        tx.commit()?;
        Ok(())
    }

    /// TCK-5cra: queue `mirror_meta` writes (a `None` value deletes the
    /// key) for the next committing write transaction
    /// ([`Store::finish_tx`]) or an explicit [`Store::mirror_meta_flush`].
    /// A command that fails before writing never lands them; the next
    /// pre-flight recomputes them from the world.
    pub fn mirror_meta_defer(&self, entries: &[(&str, Option<&str>)]) {
        self.pending_meta.borrow_mut().extend(
            entries
                .iter()
                .map(|(key, value)| (key.to_string(), value.map(str::to_string))),
        );
    }

    /// TCK-5cra: drop the deferred `mirror_meta` writes unwritten — the
    /// end of a command's scope on a long-lived handle.
    pub fn mirror_meta_discard_pending(&self) {
        self.pending_meta.borrow_mut().clear();
    }

    /// TCK-5cra: write the deferred `mirror_meta` entries now (in their
    /// own transaction; nothing queued is a no-op).
    pub(crate) fn mirror_meta_flush(&self) -> Result<(), TicketError> {
        let pending = std::mem::take(&mut *self.pending_meta.borrow_mut());
        if pending.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        write_meta(
            &tx,
            pending
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_deref())),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// [`Store::finish_tx`]'s half of the deferral: write the queue inside
    /// the caller's open transaction (the queue is cleared once it
    /// commits).
    pub(super) fn flush_pending_meta_in_tx(&self) -> Result<(), TicketError> {
        let pending = self.pending_meta.borrow();
        write_meta(
            &self.conn,
            pending
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_deref())),
        )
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
        history_record_in(&tx, ticket, name, hash, generated_at)?;
        tx.commit()?;
        Ok(())
    }

    /// Every bookkeeping row of ONE just-written mirror file in one
    /// transaction (TCK-stcf): the `mirror_state` row, the generation
    /// history of a regression-tracked file, and a `ticket.md`'s generated
    /// `parent:` and link/tombstone lines. One commit (one WAL sync)
    /// instead of one per statement — and the rows land all-or-nothing.
    pub fn mirror_record_generation(
        &self,
        record: &GenerationRecord<'_>,
    ) -> Result<(), TicketError> {
        let tx = self.conn.unchecked_transaction()?;
        self.mirror_record(
            record.path,
            record.hash,
            record.generated_at,
            record.ticket_revision,
        )?;
        if let Some((ticket, name)) = record.history {
            history_record_in(&self.conn, ticket, name, record.hash, record.generated_at)?;
        }
        if let Some((ticket, parent, lines)) = &record.ticket_md {
            self.mirror_parent_record(ticket, *parent)?;
            self.mirror_lines_record(ticket, lines)?;
        }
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
    // `?1` is the prefix (old dir), `?2` the bound, `?3` the new dir.
    let upper = prefix_upper_bound(old_dir);
    let sql = prefix_sql(
        "UPDATE mirror_state SET path = ?3 || substr(path, length(?1) + 1) WHERE {W}",
        upper.is_some(),
    );
    Ok(match &upper {
        Some(upper) => conn.execute(&sql, params![old_dir, upper, new_dir])?,
        // No `?2` in the unbounded clause; keep `?3` numbered.
        None => conn.execute(&sql.replace("?3", "?2"), params![old_dir, new_dir])?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upper_bound_edge_cases() {
        assert_eq!(
            prefix_upper_bound("docs/tasks/A-").as_deref(),
            Some("docs/tasks/A.")
        );
        assert_eq!(prefix_upper_bound("a/").as_deref(), Some("a0"));
        assert_eq!(prefix_upper_bound("x\u{e9}").as_deref(), Some("x\u{ea}"));
        assert_eq!(
            prefix_upper_bound("x\u{d7ff}").as_deref(),
            Some("x\u{e000}")
        );
        assert_eq!(prefix_upper_bound("x\u{10ffff}").as_deref(), Some("y"));
        assert_eq!(
            prefix_upper_bound("ab\u{10ffff}\u{10ffff}").as_deref(),
            Some("ac")
        );
        assert_eq!(prefix_upper_bound("\u{10ffff}"), None);
        assert_eq!(prefix_upper_bound(""), None);
    }

    /// Every string starting with the prefix sorts below the bound, and
    /// the bound itself does not start with the prefix.
    #[test]
    fn upper_bound_is_tight() {
        for prefix in ["P-", "é", "\u{d7ff}", "a\u{10ffff}", "z\u{7f}"] {
            let upper = prefix_upper_bound(prefix).unwrap();
            assert!(!upper.starts_with(prefix));
            assert!(upper.as_str() > prefix);
            for tail in ["", "\u{0}", "zzz", "\u{10ffff}\u{10ffff}"] {
                assert!(format!("{prefix}{tail}") < upper, "{prefix:?}{tail:?}");
            }
        }
    }

    const NEIGHBOURS: &[&str] = &[
        "docs/tasks/PRJ-k3v9-A/spec.md",
        "docs/tasks/PRJ-k3v9-A/ticket.md",
        "docs/tasks/PRJ-k3v9-A/assets/x.png",
        "docs/tasks/PRJ-k3v9x-B/ticket.md",
        "docs/tasks/PRJ-k3v9.x",
        "docs/tasks/PRJ-k3v9",
        "docs/tasks/PRJ_k3v9-C/ticket.md",
        "docs/tasks/PRJ-k3v9-A_b/ticket.md",
        "docs/tasks/PRJ-k3v9-Ünïcødé/ticket.md",
        "docs/tasks/PRJ-k3v9-Üz/ticket.md",
        "docs/tasks/PRJ-k3v9-Ü/ticket.md",
        "docs/tasks/PRJ-k3v9-V/ticket.md",
        "docs/tasks/PRJ-k3v9-\u{d7ff}/ticket.md",
        "docs/tasks/PRJ-k3v9-\u{e000}/ticket.md",
        "docs/tasks/PRJ-k3v9-\u{10ffff}/ticket.md",
        "docs/tasks/PRJ-k3v9/ticket.md",
        "docs/tasksX/PRJ-k3v9-A/ticket.md",
        "docs/tasks.md",
    ];

    const PREFIXES: &[&str] = &[
        "docs/tasks/PRJ-k3v9-",
        "docs/tasks/PRJ-k3v9-A/",
        "docs/tasks/PRJ-k3v9-A",
        "docs/tasks/PRJ-k3v9",
        "docs/tasks/PRJ_k3v9-",
        "docs/tasks/PRJ-k3v9-Ü",
        "docs/tasks/PRJ-k3v9-\u{d7ff}",
        "docs/tasks/PRJ-k3v9-\u{10ffff}",
        "docs/tasks/",
        "docs/tasks",
        "\u{10ffff}",
        "",
    ];

    fn seeded() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        for path in NEIGHBOURS {
            store.mirror_record(path, "h", "t", "r").unwrap();
        }
        (dir, store)
    }

    /// The pre-TCK-stcf predicate, the oracle.
    fn substr_paths(store: &Store, prefix: &str) -> Vec<String> {
        let mut stmt = store
            .conn
            .prepare(
                "SELECT path FROM mirror_state WHERE substr(path, 1, length(?1)) = ?1 \
                 ORDER BY path",
            )
            .unwrap();
        stmt.query_map(params![prefix], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    }

    fn all_paths(store: &Store) -> Vec<String> {
        store
            .mirror_states()
            .unwrap()
            .into_iter()
            .map(|state| state.path)
            .collect()
    }

    #[test]
    fn range_queries_match_the_substr_oracle() {
        let (_dir, store) = seeded();
        for prefix in PREFIXES {
            let expected = substr_paths(&store, prefix);
            assert_eq!(
                store.mirror_paths_with_prefix(prefix).unwrap(),
                expected,
                "{prefix:?}"
            );
            let states: Vec<String> = store
                .mirror_states_with_prefix(prefix)
                .unwrap()
                .into_iter()
                .map(|state| state.path)
                .collect();
            assert_eq!(states, expected, "{prefix:?}");
        }
    }

    #[test]
    fn range_delete_matches_the_substr_oracle() {
        for prefix in PREFIXES {
            let (_dir, store) = seeded();
            let doomed = substr_paths(&store, prefix);
            let mut expected = all_paths(&store);
            expected.retain(|path| !doomed.contains(path));
            assert_eq!(store.mirror_delete_prefix(prefix).unwrap(), doomed.len());
            assert_eq!(all_paths(&store), expected, "{prefix:?}");
        }
    }

    #[test]
    fn range_rename_matches_the_substr_oracle() {
        for prefix in PREFIXES {
            for new in ["docs/tasks/NEW-1-x", "docs/tasks/PRJ-k3v9-A-longer"] {
                let (_dir, store) = seeded();
                let moving = substr_paths(&store, prefix);
                let mut expected: Vec<String> = all_paths(&store)
                    .into_iter()
                    .map(|path| match moving.contains(&path) {
                        true => format!("{new}{}", &path[prefix.len()..]),
                        false => path,
                    })
                    .collect();
                expected.sort();
                expected.dedup();
                let moved = store.mirror_rename_prefix(prefix, new);
                // A rename onto an existing path is a PK conflict — the
                // same failure either way; skip the comparison then.
                if expected.len() != NEIGHBOURS.len() {
                    assert!(moved.is_err(), "{prefix:?} -> {new:?}");
                    continue;
                }
                assert_eq!(moved.unwrap(), moving.len(), "{prefix:?} -> {new:?}");
                assert_eq!(all_paths(&store), expected, "{prefix:?} -> {new:?}");
            }
        }
    }

    #[test]
    fn prefix_query_searches_the_primary_key() {
        let (_dir, store) = seeded();
        let sql = format!(
            "EXPLAIN QUERY PLAN {}",
            prefix_sql(
                "SELECT path FROM mirror_state WHERE {W} ORDER BY path",
                true
            )
        );
        let plan: Vec<String> = store
            .conn
            .prepare(&sql)
            .unwrap()
            .query_map(
                params!["docs/tasks/PRJ-k3v9-", "docs/tasks/PRJ-k3v9."],
                |row| row.get::<_, String>(3),
            )
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let plan = plan.join("\n");
        assert!(
            plan.contains("SEARCH mirror_state USING")
                && plan.contains("sqlite_autoindex_mirror_state_1 (path>? AND path<?)"),
            "{plan}"
        );
    }
}
