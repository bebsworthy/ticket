//! Ticket id aliases (TCK-0128, schema v12): the permanent, append-only
//! old→new map `ticket migrate ids` writes, and the resolution every
//! per-ticket core runs first so a legacy id (`TCK-0042`) keeps resolving
//! on every surface after the migration.
//!
//! The migration's database half lives here too
//! ([`Store::migrate_ticket_ids`]): ONE transaction that re-keys every
//! id-keyed table, records the aliases, rewrites id mentions in every
//! text column but the discussion log's (TCK-0131: comment, question and
//! suggestion texts are shared log content), re-anchors comments,
//! recomputes hashes and reindexes FTS — all through the store, so
//! nothing goes unindexed.

use rusqlite::{params, Connection, OptionalExtension};

use crate::clock::now_utc;
use crate::error::{ErrorKind, TicketError};

use super::tickets::finish_tx;
use super::Store;

/// Record `old → new` inside the caller's transaction. Idempotent for the
/// same pair; a Conflict when `old` is already aliased to a different id,
/// or `new` already carries a different alias.
pub(super) fn record_alias_tx(conn: &Connection, old: &str, new: &str) -> Result<(), TicketError> {
    let existing: Option<String> = conn
        .query_row(
            "SELECT new_id FROM ticket_aliases WHERE old_id = ?1",
            params![old],
            |row| row.get(0),
        )
        .optional()?;
    match existing {
        Some(target) if target == new => return Ok(()),
        Some(target) => {
            return Err(TicketError::new(
                ErrorKind::Conflict,
                format!("{old} is already an alias of {target}, not {new}"),
            ))
        }
        None => {}
    }
    let previous: Option<String> = conn
        .query_row(
            "SELECT old_id FROM ticket_aliases WHERE new_id = ?1",
            params![new],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(previous) = previous {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!("{new} already carries the alias {previous}, not {old}"),
        ));
    }
    conn.execute(
        "INSERT INTO ticket_aliases (old_id, new_id, migrated_at) VALUES (?1, ?2, ?3)",
        params![old, new, now_utc()],
    )?;
    Ok(())
}

/// What [`Store::migrate_ticket_ids`] changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdMigrationReport {
    /// Tickets re-keyed.
    pub tickets: usize,
    /// Id mentions rewritten across every text column.
    pub mentions: usize,
}

impl Store {
    /// The canonical id a user-typed `raw` id names (TCK-0128): the
    /// [`crate::ids::canonical`] spelling when it is a ticket row; else the
    /// alias target when it is a migrated legacy id; else the canonical
    /// spelling unchanged, so the caller's NotFound names it.
    pub fn resolve_ticket_id(&self, raw: &str) -> Result<String, TicketError> {
        let id = crate::ids::canonical(raw);
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM tickets WHERE id = ?1 \
                 UNION ALL SELECT new_id FROM ticket_aliases WHERE old_id = ?1 LIMIT 1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.unwrap_or(id))
    }

    /// The alias target of a legacy id, if one was recorded.
    pub fn alias_target(&self, old: &str) -> Result<Option<String>, TicketError> {
        Ok(self
            .conn
            .query_row(
                "SELECT new_id FROM ticket_aliases WHERE old_id = ?1",
                params![old],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Every alias, `(old, new)`, old-id order.
    pub fn list_aliases(&self) -> Result<Vec<(String, String)>, TicketError> {
        let mut stmt = self
            .conn
            .prepare("SELECT old_id, new_id FROM ticket_aliases ORDER BY old_id")?;
        let rows = stmt
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Record one alias in its own transaction (adoption of a `was:` line
    /// on an already-existing row).
    pub fn record_alias(&self, old: &str, new: &str) -> Result<(), TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = record_alias_tx(conn, old, new);
        finish_tx(conn, result)
    }

    /// Every ticket id (tombstones included) with its local `num`, `num`
    /// order — the migration map's input order.
    pub fn ticket_ids_by_num(&self) -> Result<Vec<String>, TicketError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM tickets ORDER BY num, id")?;
        let rows = stmt
            .query_map((), |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// A consistent snapshot of the whole database (WAL included) into a
    /// new file — `VACUUM INTO` (the migration backup, TCK-0128). Fails
    /// when `path` exists.
    pub fn backup_into(&self, path: &std::path::Path) -> Result<(), TicketError> {
        let path = path.to_str().ok_or_else(|| {
            TicketError::new(
                ErrorKind::Invalid,
                format!("backup path {} is not valid UTF-8", path.display()),
            )
        })?;
        self.conn.execute("VACUUM INTO ?1", params![path])?;
        Ok(())
    }

    /// The database half of `ticket migrate ids` (TCK-0128), as ONE
    /// transaction with deferred foreign keys (the schema has no `ON UPDATE
    /// CASCADE`): re-key every id-keyed table for each `old → new` pair of
    /// `map`, re-normalize `related` (`a < b`), move `mirror_state` paths
    /// from `<rel_task>/<old>-` to `<rel_task>/<new>-`, record the aliases,
    /// then rewrite id mentions in every text column of every ticket
    /// (tombstones included; TCK-0131: not the discussion texts, which are
    /// log content) with `rewrite` — comments re-anchor against
    /// the rewritten documents — and finally recompute every hash and
    /// reindex FTS. `modified_at` is kept. COMMIT checks the FKs. With
    /// `dry_run` the transaction runs for its report and is rolled back.
    pub fn migrate_ticket_ids(
        &self,
        map: &[(String, String)],
        rel_task: &str,
        rewrite: &dyn Fn(&str) -> (String, usize),
        dry_run: bool,
    ) -> Result<IdMigrationReport, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = migrate_tx(conn, map, rel_task, rewrite);
        let result = match result {
            Ok(report) => {
                // Deferred FKs are checked at COMMIT; check explicitly first
                // so a violation is a clean error + rollback.
                let violations: i64 = conn
                    .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", (), |row| {
                        row.get(0)
                    })
                    .unwrap_or(0);
                if violations > 0 {
                    Err(TicketError::new(
                        ErrorKind::Storage,
                        format!(
                            "id migration left {violations} foreign-key violation(s) — rolled \
                             back, nothing changed"
                        ),
                    ))
                } else {
                    Ok(report)
                }
            }
            Err(err) => Err(err),
        };
        if dry_run {
            // The dry run executes the whole transaction for its counts,
            // then rolls it back: nothing is written.
            let _ = conn.execute("ROLLBACK", ());
            return result;
        }
        finish_tx(conn, result)
    }
}

/// Whether a table exists (the lazily created embedding tables).
fn table_exists(conn: &Connection, name: &str) -> Result<bool, TicketError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        params![name],
        |row| row.get(0),
    )?)
}

fn migrate_tx(
    conn: &Connection,
    map: &[(String, String)],
    rel_task: &str,
    rewrite: &dyn Fn(&str) -> (String, usize),
) -> Result<IdMigrationReport, TicketError> {
    conn.execute_batch("PRAGMA defer_foreign_keys = ON;")?;
    let embeddings = table_exists(conn, "embeddings")?;
    let embeddings_state = table_exists(conn, "embeddings_state")?;
    let mut report = IdMigrationReport::default();
    for (old, new) in map {
        if old == new {
            continue;
        }
        let changed = conn.execute(
            "UPDATE tickets SET id = ?2 WHERE id = ?1",
            params![old, new],
        )?;
        if changed == 0 {
            return Err(TicketError::new(
                ErrorKind::NotFound,
                format!("id migration: ticket {old} not found"),
            ));
        }
        report.tickets += 1;
        // The index rows go; every ticket is reindexed at the end.
        super::fts::remove_ticket_rows_in_tx(conn, old)?;
        for sql in [
            "UPDATE blocks SET blocker = ?2 WHERE blocker = ?1",
            "UPDATE blocks SET blocked = ?2 WHERE blocked = ?1",
            "UPDATE parents SET child = ?2 WHERE child = ?1",
            "UPDATE parents SET parent = ?2 WHERE parent = ?1",
            "UPDATE mirror_parents SET ticket = ?2 WHERE ticket = ?1",
            "UPDATE mirror_parents SET parent = ?2 WHERE parent = ?1",
            // TCK-0132: the baseline lists keep their old ids; the
            // importer resolves every baseline id through the aliases.
            "UPDATE mirror_lines SET ticket = ?2 WHERE ticket = ?1",
            "UPDATE comments SET ticket = ?2 WHERE ticket = ?1",
            "UPDATE questions SET ticket = ?2 WHERE ticket = ?1",
            "UPDATE assets SET ticket = ?2 WHERE ticket = ?1",
            // TCK-0131: the discussion log is keyed by ticket (its lines
            // name no ticket id, so they move verbatim).
            "UPDATE discussion_events SET ticket = ?2 WHERE ticket = ?1",
            "UPDATE discussion_aliases SET ticket = ?2 WHERE ticket = ?1",
            // TCK-0138: the plan's items (FKs are deferred in this tx).
            "UPDATE plan_items SET ticket_id = ?2 WHERE ticket_id = ?1",
        ] {
            run_rekey(conn, sql, old, new)?;
        }
        if embeddings {
            run_rekey(
                conn,
                "UPDATE embeddings SET ticket = ?2 WHERE ticket = ?1",
                old,
                new,
            )?;
        }
        if embeddings_state {
            run_rekey(
                conn,
                "UPDATE embeddings_state SET ticket = ?2 WHERE ticket = ?1",
                old,
                new,
            )?;
        }
        // `related` is stored once, normalized a < b: re-key by delete +
        // re-insert so the new pair is normalized again.
        let mut stmt = conn.prepare("SELECT a, b FROM related WHERE a = ?1 OR b = ?1")?;
        let pairs = stmt
            .query_map(params![old], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        conn.execute("DELETE FROM related WHERE a = ?1 OR b = ?1", params![old])?;
        for (a, b) in pairs {
            let a = if a == *old { new.clone() } else { a };
            let b = if b == *old { new.clone() } else { b };
            let (a, b) = if a < b { (a, b) } else { (b, a) };
            conn.execute(
                "INSERT OR IGNORE INTO related (a, b) VALUES (?1, ?2)",
                params![a, b],
            )?;
        }
        super::mirror_state::rename_prefix_tx(
            conn,
            &format!("{rel_task}/{old}-"),
            &format!("{rel_task}/{new}-"),
        )?;
        record_alias_tx(conn, old, new)?;
    }
    report.mentions = rewrite_mentions_tx(conn, rewrite)?;
    // Every revision moves (the id is revision-covered); modified_at stays.
    let mut stmt = conn.prepare("SELECT id FROM tickets ORDER BY id")?;
    let ids = stmt
        .query_map((), |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in &ids {
        let mut ticket = super::tickets::require_ticket(conn, id)?;
        crate::hashes::recompute_hashes(&mut ticket);
        conn.execute(
            "UPDATE tickets SET desc_hash = ?1, spec_hash = ?2, revision = ?3 WHERE id = ?4",
            params![ticket.desc_hash, ticket.spec_hash, ticket.revision, id],
        )?;
        super::fts::reindex_ticket_in_tx(conn, id)?;
    }
    Ok(report)
}

/// One re-key statement (the column is a plain value; FKs are deferred).
fn run_rekey(conn: &Connection, sql: &str, old: &str, new: &str) -> Result<(), TicketError> {
    conn.execute(sql, params![old, new])?;
    Ok(())
}

/// Rewrite id mentions in every text column (TCK-0128 matching rule — the
/// caller's `rewrite`), returning the number of mentions rewritten.
/// Comments: `src_text` first, then the documents are rewritten and every
/// comment re-anchored against the rewritten document (the exact phase
/// re-finds each quote even when the id length shifts columns).
fn rewrite_mentions_tx(
    conn: &Connection,
    rewrite: &dyn Fn(&str) -> (String, usize),
) -> Result<usize, TicketError> {
    let mut total = 0usize;
    // Plain text columns keyed by a text primary key.
    let mut text_columns = |table: &str, key: &str, column: &str| -> Result<(), TicketError> {
        let mut stmt = conn.prepare(&format!(
            "SELECT {key}, {column} FROM {table} WHERE {column} IS NOT NULL"
        ))?;
        let rows = stmt
            .query_map((), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (key_value, text) in rows {
            let (next, count) = rewrite(&text);
            if count > 0 {
                total += count;
                conn.execute(
                    &format!("UPDATE {table} SET {column} = ?1 WHERE {key} = ?2"),
                    params![next, key_value],
                )?;
            }
        }
        Ok(())
    };
    text_columns("tickets", "id", "title")?;
    // TCK-0131: comment/question/answer/suggestion texts are discussion
    // log content — append-only and shared with every clone, so they are
    // NOT rewritten (a legacy mention keeps resolving through the ticket
    // alias). `src_text` is anchor cache, never logged: it is rewritten so
    // the re-anchoring below still finds each quote.
    text_columns("comments", "id", "src_text")?;
    text_columns("assets", "id", "caption")?;
    // Documents: rewrite, then re-anchor that document's comments.
    let mut stmt = conn.prepare("SELECT id, description, spec FROM tickets ORDER BY id")?;
    let rows = stmt
        .query_map((), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, description, spec) in rows {
        for (target, column, old_doc) in [
            (super::ContentTarget::Desc, "description", description),
            (super::ContentTarget::Spec, "spec", spec),
        ] {
            let (new_doc, count) = rewrite(&old_doc);
            if count == 0 {
                continue;
            }
            total += count;
            conn.execute(
                &format!("UPDATE tickets SET {column} = ?1 WHERE id = ?2"),
                params![new_doc, id],
            )?;
            super::comments::reanchor_in_tx(conn, &id, target, &old_doc, &new_doc)?;
        }
    }
    Ok(total)
}
