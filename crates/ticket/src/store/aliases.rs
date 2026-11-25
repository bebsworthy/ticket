//! Ticket id aliases (TCK-0128, schema v12): the permanent, append-only
//! old→new map, and the resolution every per-ticket core runs first so a
//! legacy id (`TCK-0042`) keeps resolving on every surface.
//!
//! Written by adoption of a `was:` line ([`Store::record_alias`], and the
//! adoption insert); historically by `ticket migrate ids` (TCK-0128,
//! removed in TCK-47ms).

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::clock::now_utc;
use crate::error::{ErrorKind, TicketError};

use super::{IdHit, Store};

/// How many tickets an id that is the start of several ones lists.
pub const MAX_ID_MATCHES: usize = 8;

/// The ticket a command that only reads was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadId {
    /// The whole id, canonical.
    pub id: String,
    /// The ticket's title, when what was asked for was not its whole id.
    pub part_of: Option<String>,
}

/// What an id that is not whole may mean.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdMatches {
    /// At most [`MAX_ID_MATCHES`], open tickets first.
    pub tickets: Vec<IdHit>,
    /// There are more.
    pub more: bool,
}

/// What a written ticket id names, for showing a mention (TCK-ag4w).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketRef {
    pub id: String,
    pub title: String,
    pub status: String,
    pub deleted: bool,
}

impl IdMatches {
    /// One indented line per ticket, each after a line break.
    pub fn lines(&self) -> String {
        let mut lines = String::new();
        for hit in &self.tickets {
            lines.push_str(&format!("\n  {} · {} [{}]", hit.id, hit.title, hit.status));
        }
        if self.more {
            lines.push_str("\n  … and more");
        }
        lines
    }

    /// The same as an entry of an error's `details.partial_ids`.
    pub fn json(&self, given: &str) -> Value {
        let tickets = self
            .tickets
            .iter()
            .map(|hit| json!({ "id": hit.id, "title": hit.title, "status": hit.status }));
        json!({
            "given": given.trim(),
            "matches": tickets.collect::<Vec<_>>(),
            "more": self.more,
        })
    }
}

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

    /// [`Store::resolve_ticket_id`] for a command that only **reads**
    /// (TCK-rzaz, SPEC §6 "Part of an id"): an id that names no ticket may
    /// also be the start of one, of the project `shortcode`. Several are an
    /// error that lists them; none leaves the id to the caller's NotFound.
    /// Only `read_id` calls this: a write takes whole ids.
    pub fn resolve_read_id(&self, shortcode: &str, raw: &str) -> Result<ReadId, TicketError> {
        let matches = self.id_matches(shortcode, raw)?;
        match &matches.tickets[..] {
            [] => Ok(ReadId {
                id: self.resolve_ticket_id(raw)?,
                part_of: None,
            }),
            [only] => Ok(ReadId {
                id: only.id.clone(),
                part_of: Some(only.title.clone()),
            }),
            _ => Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "{} is the start of several ticket ids in project {shortcode} — write more \
                     of it:{}",
                    raw.trim(),
                    matches.lines()
                ),
            )
            .with_details(json!({ "partial_ids": [matches.json(raw)] }))),
        }
    }

    /// The tickets `raw` may mean in the project `shortcode` although it is
    /// not a whole id: the one whose suffix it is, deleted or not; else the
    /// live ones whose id it is the start of. Nothing for a whole id.
    pub fn id_matches(&self, shortcode: &str, raw: &str) -> Result<IdMatches, TicketError> {
        let part = crate::ids::part(shortcode, raw);
        let ids: Vec<String> = [raw]
            .into_iter()
            .chain(part.as_deref())
            .map(str::to_string)
            .collect();
        let mut named = self.ticket_refs(&ids)?.into_iter();
        let (Some(None), Some(part)) = (named.next(), part) else {
            return Ok(IdMatches::default());
        };
        if let Some(whole) = named.next().flatten() {
            return Ok(IdMatches {
                tickets: vec![IdHit {
                    id: whole.id,
                    ticket: None,
                    title: whole.title,
                    status: whole.status,
                }],
                more: false,
            });
        }
        let mut tickets = self.tickets_by_prefix(&part, MAX_ID_MATCHES as u32 + 1)?;
        let more = tickets.len() > MAX_ID_MATCHES;
        tickets.truncate(MAX_ID_MATCHES);
        Ok(IdMatches { tickets, more })
    }

    /// The ticket each of `raw` names (as [`Store::resolve_ticket_id`]
    /// reads it, deleted tickets included), in order; `None` names nothing.
    pub fn ticket_refs(&self, raw: &[String]) -> Result<Vec<Option<TicketRef>>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, status, deleted_at IS NOT NULL AS deleted FROM tickets \
              WHERE id = COALESCE((SELECT id FROM tickets WHERE id = ?1), \
                                  (SELECT new_id FROM ticket_aliases WHERE old_id = ?1))",
        )?;
        raw.iter()
            .map(|raw| {
                stmt.query_row(params![crate::ids::canonical(raw)], |row| {
                    Ok(TicketRef {
                        id: row.get("id")?,
                        title: row.get("title")?,
                        status: row.get("status")?,
                        deleted: row.get("deleted")?,
                    })
                })
                .optional()
                .map_err(TicketError::from)
            })
            .collect()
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
        self.finish_tx(result)
    }
}
