//! What the activity feed reads (TCK-9trw): the tickets with their status
//! histories, the logged events without their lines, and what one row of a
//! page says. Reads only; [`Store::reading`] makes one snapshot of them.

use rusqlite::{params, params_from_iter, OptionalExtension};

use crate::activity::ActorFilter;
use crate::actor::AGENT_PREFIX;
use crate::discussion::{Op, QuestionBody};
use crate::error::{ErrorKind, TicketError};
use crate::model::{decode_status_history, StatusEntry};
use crate::{asset_log, discussion};

use super::discussion::parse_lines;
use super::Store;

/// The per-ticket logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventLog {
    Discussion,
    Assets,
}

impl EventLog {
    fn table(self) -> &'static str {
        match self {
            EventLog::Discussion => "discussion_events",
            EventLog::Assets => "asset_events",
        }
    }
}

/// One ticket, tombstones included.
#[derive(Debug, Clone)]
pub struct ActivityTicket {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub deleted: bool,
    /// Empty when nothing is recorded (pre-TCK-0118).
    pub history: Vec<StatusEntry>,
}

/// One logged event, without its payload.
#[derive(Debug, Clone)]
pub struct LoggedEvent {
    pub ticket: String,
    pub eid: String,
    pub entity: String,
    pub at: String,
    pub n: i64,
    pub op: String,
}

impl Store {
    /// Run `read` on one snapshot of the database.
    pub fn reading<T>(
        &self,
        read: impl FnOnce() -> Result<T, TicketError>,
    ) -> Result<T, TicketError> {
        let tx = self.conn.unchecked_transaction()?;
        let out = read()?;
        tx.finish()?;
        Ok(out)
    }

    /// Every ticket, or `ticket` alone.
    pub fn activity_tickets(
        &self,
        ticket: Option<&str>,
    ) -> Result<Vec<ActivityTicket>, TicketError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, created_at, deleted_at IS NOT NULL, status_history \
             FROM tickets WHERE ?1 IS NULL OR id = ?1",
        )?;
        let mut rows = stmt.query(params![ticket])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(ActivityTicket {
                id: row.get(0)?,
                title: row.get(1)?,
                created_at: row.get(2)?,
                deleted: row.get(3)?,
                history: decode_status_history(row.get::<_, Option<String>>(4)?.as_deref()),
            });
        }
        Ok(out)
    }

    /// The events of `log` with one of `ops`: of `ticket` alone, stamped
    /// `until` or before, by an actor `actor` admits. No order.
    pub fn activity_events(
        &self,
        log: EventLog,
        ops: &[&str],
        ticket: Option<&str>,
        until: Option<&str>,
        actor: Option<&ActorFilter>,
    ) -> Result<Vec<LoggedEvent>, TicketError> {
        if ops.is_empty() {
            return Ok(Vec::new());
        }
        let mut sql = format!(
            "SELECT ticket, eid, entity, at, n, op FROM {} WHERE op IN ({})",
            log.table(),
            vec!["?"; ops.len()].join(", ")
        );
        let mut values: Vec<String> = ops.iter().map(ToString::to_string).collect();
        let mut and = |sql: &mut String, condition: &str, value: String| {
            sql.push_str(" AND ");
            sql.push_str(condition);
            values.push(value);
        };
        if let Some(ticket) = ticket {
            and(&mut sql, "ticket = ?", ticket.to_string());
        }
        if let Some(until) = until {
            and(&mut sql, "at <= ?", until.to_string());
        }
        match actor {
            None => {}
            Some(ActorFilter::Agents) => and(
                &mut sql,
                "json_extract(line, '$.by') GLOB ?",
                format!("{AGENT_PREFIX}*"),
            ),
            Some(ActorFilter::Exactly(actor)) => {
                and(&mut sql, "json_extract(line, '$.by') = ?", actor.clone());
            }
        }
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params_from_iter(values), |row| {
            Ok(LoggedEvent {
                ticket: row.get(0)?,
                eid: row.get(1)?,
                entity: row.get(2)?,
                at: row.get(3)?,
                n: row.get(4)?,
                op: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// One discussion event in full.
    pub fn activity_discussion_event(
        &self,
        ticket: &str,
        eid: &str,
    ) -> Result<discussion::Event, TicketError> {
        let line = self.activity_line(EventLog::Discussion, ticket, eid)?;
        discussion::parse_line(&line).map_err(|err| unreadable(ticket, &err))
    }

    /// One asset event in full.
    pub fn activity_asset_event(
        &self,
        ticket: &str,
        eid: &str,
    ) -> Result<asset_log::Event, TicketError> {
        let line = self.activity_line(EventLog::Assets, ticket, eid)?;
        asset_log::parse_line(&line).map_err(|err| unreadable(ticket, &err))
    }

    fn activity_line(&self, log: EventLog, ticket: &str, eid: &str) -> Result<String, TicketError> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT line FROM {} WHERE ticket = ?1 AND eid = ?2",
            log.table()
        ))?;
        Ok(stmt.query_row(params![ticket, eid], |row| row.get(0))?)
    }

    /// A comment's text, and whether it was removed.
    pub fn activity_comment(&self, id: &str) -> Result<Option<(String, bool)>, TicketError> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT text, deleted_at IS NOT NULL FROM comments WHERE id = ?1")?;
        Ok(stmt
            .query_row(params![id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?)
    }

    /// A question's text.
    pub fn activity_question(&self, id: &str) -> Result<Option<String>, TicketError> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT question FROM questions WHERE id = ?1")?;
        Ok(stmt.query_row(params![id], |row| row.get(0)).optional()?)
    }

    /// An asset's name, and whether it was removed.
    pub fn activity_asset(&self, id: &str) -> Result<Option<(String, bool)>, TicketError> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT filename, deleted_at IS NOT NULL FROM assets WHERE id = ?1")?;
        Ok(stmt
            .query_row(params![id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?)
    }

    /// What the question of `event` asked when `event` was written.
    pub fn activity_question_body(
        &self,
        ticket: &str,
        event: &discussion::Event,
    ) -> Result<Option<QuestionBody>, TicketError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT line FROM discussion_events WHERE ticket = ?1 AND entity = ?2 \
             AND op IN ('question.add', 'question.edit') AND (at, n, eid) < (?3, ?4, ?5) \
             ORDER BY at DESC, n DESC, eid DESC LIMIT 1",
        )?;
        let line: Option<String> = stmt
            .query_row(
                params![ticket, event.id, event.at, event.n, event.eid],
                |row| row.get(0),
            )
            .optional()?;
        let Some(line) = line else { return Ok(None) };
        let body = parse_lines(ticket, &[line])?
            .pop()
            .and_then(|event| match event.op {
                Op::QuestionAdd { body, .. } | Op::QuestionEdit { body } => Some(body),
                _ => None,
            });
        Ok(body)
    }
}

fn unreadable(ticket: &str, reason: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Storage,
        format!("a stored event of {ticket} is unreadable: {reason}"),
    )
}
