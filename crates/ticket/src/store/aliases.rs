//! Ticket id aliases (TCK-0128, schema v12): the permanent, append-only
//! old→new map, and the resolution every per-ticket core runs first so a
//! legacy id (`TCK-0042`) keeps resolving on every surface.
//!
//! Written by adoption of a `was:` line ([`Store::record_alias`], and the
//! adoption insert); historically by `ticket migrate ids` (TCK-0128,
//! removed in TCK-47ms).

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

    /// Record one alias in its own transaction (adoption of a `was:` line
    /// on an already-existing row).
    pub fn record_alias(&self, old: &str, new: &str) -> Result<(), TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = record_alias_tx(conn, old, new);
        finish_tx(conn, result)
    }
}
