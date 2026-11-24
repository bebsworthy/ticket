//! The work streams' tables (TCK-0138, schema v17): one set of streams per
//! project, database only — never mirrored, never in git. The tables are
//! still named `plan_*` (TCK-01fd): a rename would need a migration that
//! older binaries cannot open.
//!
//! - `plan_streams(name, position, claimed_by, claimed_at)` — the streams
//!   in their order, each with its optional claim (TCK-0137's actor);
//! - `plan_stream_after(stream, "after")` — stream-to-stream ordering. A
//!   scheduling choice only: it never creates, removes or reads as a
//!   `blocks` link;
//! - `plan_items(stream, position, ticket_id)` — each stream's tickets in
//!   work order. `ticket_id` is UNIQUE (a ticket sits in at most one
//!   stream) and cascades on a purge (`ON DELETE CASCADE`).
//!
//! Every write is one transaction: [`Store::streams_replace`] swaps the whole
//! set inside `BEGIN IMMEDIATE` (claims survive by stream name), and the
//! stream claim / release are single guarded UPDATEs whose rows-affected
//! count is the verdict (the [`Store::claim_ticket`] shape).

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

use crate::error::{ErrorKind, TicketError};

use super::Store;

/// One stream as `stream set` hands it to the store: canonical ticket ids,
/// validated by the caller (names unique, `after` acyclic, tickets live).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamSpec {
    pub name: String,
    /// The streams this one comes after (names of streams in the same set).
    pub after: Vec<String>,
    /// The stream's tickets in work order.
    pub tickets: Vec<String>,
}

/// One stored stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamRow {
    pub name: String,
    /// The `after` streams, in stream order.
    pub after: Vec<String>,
    /// The stream's tickets in work order (a purged ticket is gone).
    pub tickets: Vec<String>,
    pub claimed_by: Option<String>,
    pub claimed_at: Option<String>,
}

/// A claim `stream set` dropped because its stream's name did not survive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedClaim {
    pub stream: String,
    pub claimed_by: String,
}

impl Store {
    /// All the streams, in their order.
    pub fn streams(&self) -> Result<Vec<StreamRow>, TicketError> {
        read_streams(&self.conn)
    }

    /// Replace all the streams in one `BEGIN IMMEDIATE` transaction. The
    /// claim of every stream whose name survives is kept (holder and
    /// stamp); the others are returned so the caller can say so.
    pub fn streams_replace(&self, specs: &[StreamSpec]) -> Result<Vec<DroppedClaim>, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let mut claims: Vec<(String, String, Option<String>)> = Vec::new();
            {
                let mut stmt = conn.prepare(
                    "SELECT name, claimed_by, claimed_at FROM plan_streams \
                     WHERE claimed_by IS NOT NULL ORDER BY position",
                )?;
                let rows = stmt.query_map((), |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                })?;
                for row in rows {
                    claims.push(row?);
                }
            }
            clear_tx(conn)?;
            for (position, spec) in specs.iter().enumerate() {
                let kept = claims.iter().find(|(name, _, _)| *name == spec.name);
                conn.execute(
                    "INSERT INTO plan_streams (name, position, claimed_by, claimed_at) \
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        spec.name,
                        position as i64,
                        kept.map(|(_, by, _)| by.clone()),
                        kept.and_then(|(_, _, at)| at.clone()),
                    ],
                )?;
            }
            for spec in specs {
                for after in &spec.after {
                    conn.execute(
                        "INSERT OR IGNORE INTO plan_stream_after (stream, \"after\") \
                         VALUES (?1, ?2)",
                        params![spec.name, after],
                    )?;
                }
                for (position, ticket) in spec.tickets.iter().enumerate() {
                    conn.execute(
                        "INSERT INTO plan_items (stream, position, ticket_id) VALUES (?1, ?2, ?3)",
                        params![spec.name, position as i64, ticket],
                    )?;
                }
            }
            Ok(claims
                .into_iter()
                .filter(|(name, _, _)| !specs.iter().any(|spec| spec.name == *name))
                .map(|(stream, claimed_by, _)| DroppedClaim { stream, claimed_by })
                .collect())
        })();
        self.finish_tx(result)
    }

    /// Delete the streams (claims included). Returns how many there were.
    pub fn streams_clear(&self) -> Result<usize, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = clear_tx(conn);
        self.finish_tx(result)
    }

    /// Claim stream `name` for `actor`: ONE guarded `UPDATE … WHERE name =
    /// ? AND claimed_by IS NULL`, the rows-affected count is the verdict.
    /// Strict (TCK-0137's ticket claim): a stream claimed by anyone —
    /// `actor` included — is a Conflict naming the holder (details
    /// `{stream, claimed_by, claim: "lost"}`); an unknown stream is
    /// NotFound.
    pub fn stream_claim(
        &self,
        name: &str,
        actor: &str,
        at: &str,
    ) -> Result<StreamRow, TicketError> {
        crate::actor::validate("actor", actor)?;
        let affected = self.conn.execute(
            "UPDATE plan_streams SET claimed_by = ?2, claimed_at = ?3 \
             WHERE name = ?1 AND claimed_by IS NULL",
            params![name, actor, at],
        )?;
        let row = require_stream(&self.conn, name)?;
        if affected == 0 {
            let holder = row.claimed_by.clone();
            let message = match &holder {
                Some(holder) => format!("stream {name} is already claimed by {holder}"),
                None => {
                    format!("stream {name} changed concurrently — re-read the streams and retry")
                }
            };
            return Err(
                TicketError::new(ErrorKind::Conflict, message).with_details(json!({
                    "stream": name,
                    "claimed_by": holder,
                    "claim": "lost",
                })),
            );
        }
        Ok(row)
    }

    /// Release `actor`'s claim on stream `name`: compare-and-set on the
    /// claimant (`UPDATE … WHERE name = ? AND claimed_by = ?`). `Ok(true)`
    /// = released; `Ok(false)` = the stream was not claimed (a no-op);
    /// someone else's claim is a Conflict (details `{stream,
    /// claimed_by}`); an unknown stream is NotFound.
    pub fn stream_release(&self, name: &str, actor: &str) -> Result<bool, TicketError> {
        let affected = self.conn.execute(
            "UPDATE plan_streams SET claimed_by = NULL, claimed_at = NULL \
             WHERE name = ?1 AND claimed_by = ?2",
            params![name, actor],
        )?;
        if affected == 1 {
            return Ok(true);
        }
        let row = require_stream(&self.conn, name)?;
        match row.claimed_by {
            None => Ok(false),
            Some(holder) => Err(TicketError::new(
                ErrorKind::Conflict,
                format!(
                    "stream {name} is claimed by {holder}, not {actor} — only the claimant can \
                     release it"
                ),
            )
            .with_details(json!({ "stream": name, "claimed_by": holder }))),
        }
    }
}

/// Delete every stream row, inside the caller's transaction (the cascades
/// would cover the children; the explicit deletes keep it obvious).
fn clear_tx(conn: &Connection) -> Result<usize, TicketError> {
    conn.execute("DELETE FROM plan_items", ())?;
    conn.execute("DELETE FROM plan_stream_after", ())?;
    Ok(conn.execute("DELETE FROM plan_streams", ())?)
}

/// One stream by name, NotFound naming the command that lists them.
fn require_stream(conn: &Connection, name: &str) -> Result<StreamRow, TicketError> {
    let found = conn
        .query_row(
            "SELECT name FROM plan_streams WHERE name = ?1",
            params![name],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    if found.is_none() {
        return Err(TicketError::new(
            ErrorKind::NotFound,
            format!("no stream {name:?} — `ticket stream` lists them"),
        )
        .with_details(json!({ "stream": name })));
    }
    read_streams(conn)?
        .into_iter()
        .find(|row| row.name == name)
        .ok_or_else(|| {
            TicketError::new(
                ErrorKind::NotFound,
                format!("no stream {name:?} — `ticket stream` lists them"),
            )
        })
}

/// All the streams (three small scans of personal-scale tables).
fn read_streams(conn: &Connection) -> Result<Vec<StreamRow>, TicketError> {
    let mut stmt = conn
        .prepare("SELECT name, claimed_by, claimed_at FROM plan_streams ORDER BY position, name")?;
    let mut streams: Vec<StreamRow> = stmt
        .query_map((), |row| {
            Ok(StreamRow {
                name: row.get(0)?,
                after: Vec::new(),
                tickets: Vec::new(),
                claimed_by: row.get(1)?,
                claimed_at: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = conn.prepare(
        "SELECT a.stream, a.\"after\" FROM plan_stream_after a \
         JOIN plan_streams s ON s.name = a.\"after\" ORDER BY s.position, a.\"after\"",
    )?;
    let edges = stmt
        .query_map((), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (stream, after) in edges {
        if let Some(row) = streams.iter_mut().find(|row| row.name == stream) {
            row.after.push(after);
        }
    }
    let mut stmt =
        conn.prepare("SELECT stream, ticket_id FROM plan_items ORDER BY stream, position")?;
    let items = stmt
        .query_map((), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (stream, ticket) in items {
        if let Some(row) = streams.iter_mut().find(|row| row.name == stream) {
            row.tickets.push(ticket);
        }
    }
    Ok(streams)
}
