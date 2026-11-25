//! What a query reads (TCK-yj16): the live tickets with their fields, the
//! links, and which tickets have something. Reads only; [`Store::reading`]
//! makes one snapshot of them.

use std::collections::HashSet;

use rusqlite::{params, Params};

use crate::error::TicketError;
use crate::skeleton::is_skeleton;

use super::{Store, TicketOrder};

/// The fields of a live ticket that a term asks for.
#[derive(Debug, Clone)]
pub struct QueryTicket {
    pub id: String,
    pub status: String,
    pub theme: Option<String>,
    pub release: Option<i64>,
    pub assignee: Option<String>,
    pub created_at: String,
    pub modified_at: String,
    pub closed_at: Option<String>,
    pub status_changed_at: String,
}

impl Store {
    /// The live tickets, in board order.
    pub fn query_tickets(&self) -> Result<Vec<QueryTicket>, TicketError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, status, theme, release, assignee, created_at, modified_at, closed_at, \
             status_changed_at FROM tickets WHERE deleted_at IS NULL{}",
            TicketOrder::Board.sql()
        ))?;
        let rows = stmt.query_map((), |row| {
            Ok(QueryTicket {
                id: row.get(0)?,
                status: row.get(1)?,
                theme: row.get(2)?,
                release: row.get(3)?,
                assignee: row.get(4)?,
                created_at: row.get(5)?,
                modified_at: row.get(6)?,
                closed_at: row.get(7)?,
                status_changed_at: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The tickets with the words of `text` after each other in one passage.
    pub fn query_text(&self, text: &str) -> Result<HashSet<String>, TicketError> {
        let phrase = format!("\"{}\"", text.replace('"', "\"\""));
        // Through the map: the index keeps the ids beside the texts.
        self.ids(
            "SELECT ticket_id FROM fts_rows \
             WHERE fts_rowid IN (SELECT rowid FROM fts WHERE fts MATCH ?1)",
            params![phrase],
        )
    }

    /// The tickets whose spec says something; a template alone does not.
    pub fn query_with_spec(&self) -> Result<HashSet<String>, TicketError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, spec FROM tickets WHERE spec <> '' AND deleted_at IS NULL")?;
        let mut rows = stmt.query(())?;
        let mut ids = HashSet::new();
        while let Some(row) = rows.next()? {
            if !is_skeleton(row.get_ref(1)?.as_str().unwrap_or_default()) {
                ids.insert(row.get(0)?);
            }
        }
        Ok(ids)
    }

    pub fn query_with_report(&self) -> Result<HashSet<String>, TicketError> {
        self.ids("SELECT id FROM tickets WHERE report <> ''", ())
    }

    /// Open questions.
    pub fn query_with_questions(&self) -> Result<HashSet<String>, TicketError> {
        self.ids(
            "SELECT DISTINCT ticket FROM questions WHERE status = 'open'",
            (),
        )
    }

    /// Open comments.
    pub fn query_with_comments(&self) -> Result<HashSet<String>, TicketError> {
        self.ids(
            "SELECT DISTINCT ticket FROM comments WHERE status = 'open' AND deleted_at IS NULL",
            (),
        )
    }

    pub fn query_with_assets(&self) -> Result<HashSet<String>, TicketError> {
        self.ids(
            "SELECT DISTINCT ticket FROM assets WHERE deleted_at IS NULL",
            (),
        )
    }

    /// `(blocker, blocked)`, both live.
    pub fn query_blocks(&self) -> Result<Vec<(String, String)>, TicketError> {
        self.pairs(
            "SELECT b.blocker, b.blocked FROM blocks b \
             JOIN tickets a ON a.id = b.blocker AND a.deleted_at IS NULL \
             JOIN tickets t ON t.id = b.blocked AND t.deleted_at IS NULL",
        )
    }

    /// Each pair once, deleted tickets included.
    pub fn query_related(&self) -> Result<Vec<(String, String)>, TicketError> {
        self.pairs("SELECT a, b FROM related")
    }

    fn ids(&self, sql: &str, params: impl Params) -> Result<HashSet<String>, TicketError> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params, |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn pairs(&self, sql: &str) -> Result<Vec<(String, String)>, TicketError> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
