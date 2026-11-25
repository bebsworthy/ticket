//! The reason notes of status changes (TCK-s19b): `status.note` events of
//! the discussion log, appended in the transaction of the change and read
//! back joined to the status history ([`crate::status_notes`]).

use std::collections::HashMap;

use rusqlite::{params, Connection};

use crate::clock::now_utc;
use crate::discussion::{Event, Op};
use crate::error::TicketError;
use crate::model::{StatusEntry, Ticket};
use crate::status_notes::{self, StatusNote};

use super::comments::bump_modified_at;
use super::discussion::{append_local_tx, backfill_ticket_tx, parse_lines};
use super::tickets::require_ticket;
use super::Store;

impl Store {
    /// The notes on `ticket`'s status changes, oldest first.
    pub fn status_notes(&self, ticket: &Ticket) -> Result<Vec<StatusNote>, TicketError> {
        self.status_notes_on(&ticket.id, &status_notes::entries(ticket))
    }

    /// The notes of one ticket, each on one of `entries`, oldest first.
    pub fn status_notes_on(
        &self,
        ticket: &str,
        entries: &[StatusEntry],
    ) -> Result<Vec<StatusNote>, TicketError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT line FROM discussion_events WHERE ticket = ?1 AND op = 'status.note' \
             ORDER BY at, n, eid",
        )?;
        let lines = stmt
            .query_map(params![ticket], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(status_notes::join(&parse_lines(ticket, &lines)?, entries))
    }

    /// The notes of every ticket that has any, as events by ticket id (the
    /// history view's one query).
    pub fn status_note_events(&self) -> Result<HashMap<String, Vec<Event>>, TicketError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT ticket, line FROM discussion_events WHERE op = 'status.note' \
             ORDER BY ticket, at, n, eid",
        )?;
        let rows = stmt
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
        let mut out: HashMap<String, Vec<Event>> = HashMap::new();
        for (ticket, line) in rows {
            let events = parse_lines(&ticket, &[line])?;
            out.entry(ticket).or_default().extend(events);
        }
        Ok(out)
    }
}

/// Append `reason` as a note on the current status entry of `new`, the state
/// a write left `old` in, inside the caller's transaction. A write that
/// changed nothing else still touches the ticket: `modified_at` moves, the
/// revision stays.
pub(super) fn append_tx(
    conn: &Connection,
    old: &Ticket,
    new: Ticket,
    reason: &str,
    by: Option<&str>,
) -> Result<Ticket, TicketError> {
    let text = status_notes::reason(reason)?;
    backfill_ticket_tx(conn, &new.id)?;
    append_local_tx(
        conn,
        &new,
        &status_notes::target(&new.status, &new.status_changed_at),
        &new.status_changed_at,
        by,
        Op::StatusNote { text },
    )?;
    if new.modified_at == old.modified_at {
        bump_modified_at(conn, &new.id, &new.modified_at, &now_utc())?;
        return require_ticket(conn, &new.id);
    }
    Ok(new)
}
