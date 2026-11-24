//! Idempotency keys (TCK-218a, schema v23): the key a ticket was created
//! with (`task new --key`). A key names one ticket and a ticket has at most
//! one. Database-only, written inside the create transaction; a soft-deleted
//! ticket keeps its key, a purge removes it ([`Store::purge_ticket`]).

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{ErrorKind, TicketError};

use super::Store;

/// The longest key, in characters.
const KEY_MAX_CHARS: usize = 200;

/// A key is opaque text on one line, compared byte for byte.
pub(crate) fn validate_key(key: &str) -> Result<(), TicketError> {
    let problem = if key.trim().is_empty() {
        "key cannot be empty".to_string()
    } else if key.trim() != key {
        "key cannot start or end with whitespace".to_string()
    } else if let Some(ch) = key.chars().find(|ch| ch.is_control()) {
        format!("key contains a control character (U+{:04X})", u32::from(ch))
    } else if key.chars().count() > KEY_MAX_CHARS {
        format!("key is longer than {KEY_MAX_CHARS} characters")
    } else {
        return Ok(());
    };
    Err(TicketError::new(ErrorKind::Invalid, problem))
}

/// The id of the ticket created with `key`, tombstones included.
pub(super) fn ticket_of_key(conn: &Connection, key: &str) -> Result<Option<String>, TicketError> {
    Ok(conn
        .query_row(
            "SELECT ticket FROM ticket_keys WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?)
}

/// Record `key → ticket` inside the create transaction.
pub(super) fn record_key_tx(conn: &Connection, key: &str, ticket: &str) -> Result<(), TicketError> {
    conn.execute(
        "INSERT INTO ticket_keys (key, ticket) VALUES (?1, ?2)",
        params![key, ticket],
    )?;
    Ok(())
}

impl Store {
    /// The id of the ticket created with `key` (soft-deleted included).
    pub fn ticket_for_key(&self, key: &str) -> Result<Option<String>, TicketError> {
        ticket_of_key(&self.conn, key)
    }

    /// The key `id` was created with, if any.
    pub fn key_of_ticket(&self, id: &str) -> Result<Option<String>, TicketError> {
        Ok(self
            .conn
            .query_row(
                "SELECT key FROM ticket_keys WHERE ticket = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?)
    }
}
