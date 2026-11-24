//! Tickets and questions by id, whole or by its start (TCK-9hkw). Every
//! read is a search on a primary key (the alias map's aside, which only
//! holds migrated ids), so it costs the same in any size of project.

use rusqlite::{params, Row};

use crate::error::TicketError;

use super::Store;

/// What an id names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdHit {
    pub id: String,
    /// A question's ticket; `None` for a ticket.
    pub ticket: Option<String>,
    pub title: String,
    pub status: String,
}

impl IdHit {
    /// A closed ticket or a resolved question.
    pub fn is_closed(&self) -> bool {
        matches!(self.status.as_str(), "done" | "canceled" | "resolved")
    }
}

fn map_hit(row: &Row<'_>) -> rusqlite::Result<IdHit> {
    Ok(IdHit {
        id: row.get("id")?,
        ticket: row.get("ticket")?,
        title: row.get("title")?,
        status: row.get("status")?,
    })
}

/// Just past every id that starts with `prefix`: `{` follows `z`, the last
/// character of the id alphabet.
fn past(prefix: &str) -> String {
    format!("{prefix}{{")
}

impl Store {
    /// The live ticket `id` names, aliases included.
    pub fn ticket_by_id(&self, id: &str) -> Result<Option<IdHit>, TicketError> {
        let found = self.ticket_refs(&[id.to_string()])?.pop().flatten();
        Ok(found.filter(|found| !found.deleted).map(|found| IdHit {
            id: found.id,
            ticket: None,
            title: found.title,
            status: found.status,
        }))
    }

    /// Live tickets whose id starts with `prefix` and is longer, open ones
    /// first.
    pub fn tickets_by_prefix(&self, prefix: &str, limit: u32) -> Result<Vec<IdHit>, TicketError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, NULL AS ticket, title, status FROM tickets \
              WHERE id > ?1 AND id < ?2 AND deleted_at IS NULL \
              ORDER BY status IN ('done', 'canceled'), id LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![prefix, past(prefix), limit], map_hit)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The questions `qid` names, of any status: one, or for a migrated
    /// legacy id possibly one per ticket.
    pub fn questions_by_id(&self, qid: &str) -> Result<Vec<IdHit>, TicketError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, ticket, question AS title, status FROM questions \
              WHERE id = ?1 OR id IN (SELECT new FROM discussion_aliases WHERE old = ?1) \
              ORDER BY id",
        )?;
        let rows = stmt.query_map(params![qid], map_hit)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Questions whose id starts with `prefix` and is longer, unresolved
    /// ones first.
    pub fn questions_by_prefix(&self, prefix: &str, limit: u32) -> Result<Vec<IdHit>, TicketError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, ticket, question AS title, status FROM questions \
              WHERE id > ?1 AND id < ?2 ORDER BY status = 'resolved', id LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![prefix, past(prefix), limit], map_hit)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
