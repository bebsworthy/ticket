//! Claim leases (TCK-6whs, SPEC §4.1 "Leases"): the time limit on a claim,
//! in three `tickets` columns that are database-only. They are written
//! outside the revision and `modified_at`, so a heartbeat moves nothing the
//! mirror holds. A lease is set by the claim core ([`Store::claim`]) and by
//! [`Store::heartbeat`]; `update_ticket_tx` clears it when the holder changes
//! or the ticket leaves doing.

use rusqlite::{params, Connection, Row};
use serde_json::json;

use crate::clock::{after_now, now_utc};
use crate::error::{ErrorKind, TicketError};
use crate::model::{Lease, Ticket, TicketStatus};

use super::tickets::{claimed_error, deleted_mutation_error, require_ticket};
use super::Store;

/// The lease columns of a ticket row.
pub(super) fn from_row(row: &Row<'_>) -> rusqlite::Result<Option<Lease>> {
    let ttl: Option<i64> = row.get("lease_ttl")?;
    let expires_at: Option<String> = row.get("lease_expires_at")?;
    Ok(ttl
        .zip(expires_at)
        .map(|(ttl, expires_at)| Lease { ttl, expires_at }))
}

/// Start a claim's clock: held since now, under a lease of `ttl` seconds
/// (`None`: no lease). Inside the claim's transaction.
pub(super) fn start_tx(
    conn: &Connection,
    id: &str,
    ttl: Option<i64>,
) -> Result<Ticket, TicketError> {
    conn.execute(
        "UPDATE tickets SET claimed_at = ?2, lease_ttl = ?3, lease_expires_at = ?4 WHERE id = ?1",
        params![id, now_utc(), ttl, ttl.map(after_now)],
    )?;
    require_ticket(conn, id)
}

/// A claim whose lease ran out, for the notes of `next` and `ready`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ExpiredLease {
    pub id: String,
    pub assignee: String,
    pub expires_at: String,
}

impl Store {
    /// Renew the lease of a ticket `actor` holds in doing: it expires `ttl`
    /// seconds from now (`None`: what the lease already runs for). A lease
    /// that expired is renewed too, as long as nobody took the ticket.
    /// Touches only the lease: no `modified_at`, no revision, no mirror.
    pub fn heartbeat(
        &self,
        id: &str,
        actor: &str,
        ttl: Option<i64>,
    ) -> Result<Ticket, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(id, &ticket));
            }
            if ticket.assignee.as_deref() != Some(actor) {
                return Err(claimed_error(id, ticket.assignee.as_deref(), Some(actor)));
            }
            if ticket.status != TicketStatus::Doing.as_str() {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "{id} is {} — only a ticket in doing has a lease",
                        ticket.status
                    ),
                )
                .with_details(json!({ "status": ticket.status })));
            }
            let Some(ttl) = ttl.or(ticket.lease.as_ref().map(|lease| lease.ttl)) else {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "your claim of {id} has no lease to renew — give it one: \
                         `ticket task {id} heartbeat --ttl 2h`"
                    ),
                ));
            };
            conn.execute(
                "UPDATE tickets SET lease_ttl = ?2, lease_expires_at = ?3 WHERE id = ?1",
                params![id, ttl, after_now(ttl)],
            )?;
            require_ticket(conn, id)
        })();
        self.finish_tx(result)
    }

    /// The live tickets whose lease ran out, in board order.
    pub fn expired_leases(&self) -> Result<Vec<ExpiredLease>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, assignee, lease_expires_at FROM tickets \
             WHERE lease_expires_at <= ?1 AND assignee IS NOT NULL AND deleted_at IS NULL \
             ORDER BY card_rank, created_at, id",
        )?;
        let rows = stmt
            .query_map(params![now_utc()], |row| {
                Ok(ExpiredLease {
                    id: row.get(0)?,
                    assignee: row.get(1)?,
                    expires_at: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }
}
