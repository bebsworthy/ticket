//! What `ticket changes` reads and the one thing it writes (TCK-sscm):
//! every ticket's identity, status history and discussion events in one
//! snapshot, and the marks (`change_marks`, schema v26).
//!
//! A mark is the baseline a reader last marked as seen, as the JSON
//! [`crate::changes`] gives it. Database-only, per checkout: never mirrored,
//! outside every revision.

use std::collections::HashMap;

use rusqlite::{params, OptionalExtension};

use crate::error::TicketError;
use crate::model::{decode_status_history, StatusEntry};

use super::Store;

/// One ticket as it is now, tombstones included.
#[derive(Debug, Clone)]
pub struct TicketNow {
    pub id: String,
    pub title: String,
    pub status: String,
    /// The status entries; for a ticket without any (pre-TCK-0118) its
    /// current status.
    pub history: Vec<StatusEntry>,
    pub created_at: String,
    pub modified_at: String,
    pub deleted_at: Option<String>,
    /// The events a change can come from, oldest first.
    pub events: Vec<EventNow>,
}

/// One discussion event, without its payload.
#[derive(Debug, Clone)]
pub struct EventNow {
    pub eid: String,
    /// The comment or question it acts on.
    pub entity: String,
    pub at: String,
    pub op: String,
}

/// A reader's mark.
#[derive(Debug, Clone)]
pub struct ChangeMark {
    pub at: String,
    /// The baseline, as JSON.
    pub state: String,
}

impl Store {
    /// Every ticket, from one snapshot, in id order.
    pub fn tickets_now(&self) -> Result<Vec<TicketNow>, TicketError> {
        let tx = self.conn.unchecked_transaction()?;
        let mut events: HashMap<String, Vec<EventNow>> = HashMap::new();
        {
            let mut stmt = tx.prepare_cached(
                "SELECT ticket, eid, entity, at, op FROM discussion_events \
                 WHERE op IN ('comment.add', 'question.add', 'question.answer', \
                 'question.approve') ORDER BY ticket, at, n, eid",
            )?;
            let mut rows = stmt.query(())?;
            while let Some(row) = rows.next()? {
                events.entry(row.get(0)?).or_default().push(EventNow {
                    eid: row.get(1)?,
                    entity: row.get(2)?,
                    at: row.get(3)?,
                    op: row.get(4)?,
                });
            }
        }
        let tickets = {
            let mut stmt = tx.prepare_cached(
                "SELECT id, title, status, status_history, \
                 COALESCE(status_changed_at, modified_at), created_at, modified_at, deleted_at \
                 FROM tickets ORDER BY id",
            )?;
            let mut rows = stmt.query(())?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let status: String = row.get(2)?;
                let mut history =
                    decode_status_history(row.get::<_, Option<String>>(3)?.as_deref());
                if history.is_empty() {
                    history = vec![StatusEntry::new(&status, &row.get::<_, String>(4)?)];
                }
                out.push(TicketNow {
                    events: events.remove(&id).unwrap_or_default(),
                    id,
                    title: row.get(1)?,
                    status,
                    history,
                    created_at: row.get(5)?,
                    modified_at: row.get(6)?,
                    deleted_at: row.get(7)?,
                });
            }
            out
        };
        tx.finish()?;
        Ok(tickets)
    }

    /// `reader`'s mark, if it has one.
    pub fn change_mark(&self, reader: &str) -> Result<Option<ChangeMark>, TicketError> {
        Ok(self
            .conn
            .query_row(
                "SELECT at, state FROM change_marks WHERE reader = ?1",
                params![reader],
                |row| {
                    Ok(ChangeMark {
                        at: row.get(0)?,
                        state: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Set `reader`'s mark.
    pub fn set_change_mark(&self, reader: &str, at: &str, state: &str) -> Result<(), TicketError> {
        self.conn.execute(
            "INSERT INTO change_marks (reader, at, state) VALUES (?1, ?2, ?3) \
             ON CONFLICT (reader) DO UPDATE SET at = excluded.at, state = excluded.state",
            params![reader, at, state],
        )?;
        Ok(())
    }

    /// Set `reader`'s mark unless it has one.
    pub fn start_change_mark(
        &self,
        reader: &str,
        at: &str,
        state: &str,
    ) -> Result<(), TicketError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO change_marks (reader, at, state) VALUES (?1, ?2, ?3)",
            params![reader, at, state],
        )?;
        Ok(())
    }
}
