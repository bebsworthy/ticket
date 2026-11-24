//! Parent links (TCK-0116, SPEC §4.4): one parent per ticket, stored ONCE
//! on the child in the `parents` table (`child` PRIMARY KEY, `parent`,
//! schema v9); `children` is derived on read (the `blocked_by` pattern).
//!
//! **Invariance (TCK-0005, MUST hold):** like every link op, parent ops
//! never touch the ticket row — no `modified_at` bump, no revision change.
//!
//! Validation (the `blocks` order, then the parent-only rules): child
//! exists and is live → not a self-parent → same project → parent exists
//! and is live → not already this parent (duplicate, Conflict) → **no
//! cycle** (Invalid, the path in the message — unlike `blocks`, a parent
//! cycle is refused). Setting a parent on a ticket that has one REPLACES
//! it; the change reports the old one. Nesting is allowed.
//!
//! Soft delete keeps the edge (counts ignore tombstoned children); purge
//! removes it from both sides (`store/tickets.rs`).

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{ErrorKind, TicketError};
use crate::model::TicketStatus;

use super::links::{
    cross_project_error, deleted_link_error, duplicate_link_error, self_link_error,
    shortcode_prefix, LinkChange, LinkKind,
};
use super::tickets::require_ticket;
use super::Store;

/// One child row of a parent's derived `children` list (the detail/links
/// views and the status rule): id, title, status, tombstone flag. Ordered
/// by `(created_at, id)` wherever it is returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildEntry {
    pub id: String,
    pub title: String,
    pub status: String,
    /// Soft-deleted children keep their edge but never count.
    pub deleted: bool,
}

/// A parent and its LIVE children's statuses — the input of the
/// suggested-status rule (`task::parent`). `None` from
/// [`Store::parent_family`] when the parent row does not exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentFamily {
    pub parent: String,
    pub parent_status: String,
    /// Tombstoned parents never produce messages.
    pub parent_live: bool,
    /// `(id, status)` of every live child, `(created_at, id)` order.
    pub children: Vec<(String, String)>,
}

impl ParentFamily {
    /// The suggested parent status (SPEC §4.4): `None` with no live
    /// children; else the most advanced open child status (board lane
    /// order `idea < backlog < todo < doing`); with no open child, `done`
    /// when any child is done, else `canceled`. Unknown statuses do not
    /// count.
    pub fn suggestion(&self) -> Option<&'static str> {
        suggested_status(self.children.iter().map(|(_, status)| status.as_str()))
    }

    /// Ids of the open live children, `(created_at, id)` order.
    pub fn open_children(&self) -> Vec<String> {
        self.children
            .iter()
            .filter(|(_, status)| is_open_status(status))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Closed (done/canceled) live children.
    pub fn closed_count(&self) -> usize {
        self.children
            .iter()
            .filter(|(_, status)| TicketStatus::parse(status).is_some_and(TicketStatus::is_closed))
            .count()
    }

    /// Is `child` an open live child here?
    pub fn has_open_child(&self, child: &str) -> bool {
        self.children
            .iter()
            .any(|(id, status)| id == child && is_open_status(status))
    }
}

/// The open statuses in board lane order — the "advancement" order of the
/// suggested-status rule.
pub const OPEN_LANE_ORDER: [&str; 4] = ["idea", "backlog", "todo", "doing"];

/// Is `status` one of the four Open statuses?
pub fn is_open_status(status: &str) -> bool {
    OPEN_LANE_ORDER.contains(&status)
}

/// The suggested-status rule over live children's statuses (see
/// [`ParentFamily::suggestion`]). Shared with the list rows, which feed
/// it from SQL aggregates through [`suggested_from_counts`].
pub fn suggested_status<'a>(statuses: impl Iterator<Item = &'a str>) -> Option<&'static str> {
    let mut counted = false;
    let mut best: Option<usize> = None;
    let mut any_done = false;
    for status in statuses {
        let Some(parsed) = TicketStatus::parse(status) else {
            continue; // an unknown status does not count
        };
        counted = true;
        if let Some(rank) = OPEN_LANE_ORDER.iter().position(|open| *open == status) {
            best = Some(best.map_or(rank, |current| current.max(rank)));
        } else if parsed == TicketStatus::Done {
            any_done = true;
        }
    }
    if !counted {
        return None;
    }
    Some(match best {
        Some(rank) => OPEN_LANE_ORDER[rank],
        None if any_done => "done",
        None => "canceled",
    })
}

/// [`suggested_status`] from the list query's per-parent aggregates:
/// `total` live children, the max open lane rank (1-based, 0 = none),
/// and the done count.
pub(super) fn suggested_from_counts(total: i64, top_open: i64, done: i64) -> Option<String> {
    if total <= 0 {
        return None;
    }
    let status = match usize::try_from(top_open) {
        Ok(rank) if (1..=OPEN_LANE_ORDER.len()).contains(&rank) => OPEN_LANE_ORDER[rank - 1],
        _ if done > 0 => "done",
        _ => "canceled",
    };
    Some(status.to_string())
}

impl Store {
    /// The stored parent of `child` (`None` when it has none). Does not
    /// require the child to exist.
    pub fn parent_of(&self, child: &str) -> Result<Option<String>, TicketError> {
        parent_of(&self.conn, child)
    }

    /// Every parent edge, child → parent, tombstones included (the streams
    /// view reads it once instead of a query per ticket).
    pub fn parents_by_child(&self) -> Result<HashMap<String, String>, TicketError> {
        let mut stmt = self.conn.prepare("SELECT child, parent FROM parents")?;
        let rows = stmt
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<HashMap<String, String>>>()?;
        Ok(rows)
    }

    /// Set `child`'s parent (the `link add parent` op), REPLACING any
    /// existing one — the returned [`LinkChange::replaced`] names it. One
    /// `BEGIN IMMEDIATE` transaction; never touches the ticket rows.
    pub fn parent_set(&self, child: &str, parent: &str) -> Result<LinkChange, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = parent_set_tx(conn, child, parent);
        self.finish_tx(result)
    }

    /// Remove `child`'s parent edge when it is `parent` (the `link remove
    /// parent` op); any other state is the shared "no such link" NotFound.
    pub fn parent_clear(&self, child: &str, parent: &str) -> Result<LinkChange, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            require_ticket(conn, child)?;
            let removed = conn.execute(
                "DELETE FROM parents WHERE child = ?1 AND parent = ?2",
                params![child, parent],
            )?;
            if removed == 0 {
                return Err(super::links::no_such_link_error(
                    child,
                    LinkKind::Parent,
                    parent,
                ));
            }
            Ok(LinkChange {
                from: child.to_string(),
                kind: LinkKind::Parent,
                to: parent.to_string(),
                cycle: None,
                replaced: None,
            })
        })();
        self.finish_tx(result)
    }

    /// Validate that `parent` could become `child`'s parent, WITHOUT
    /// writing (the mirror importer validates before it applies anything).
    /// Same checks and messages as [`Store::parent_set`], minus the
    /// duplicate check (setting the current parent again is a no-op there).
    pub fn parent_check(&self, child: &str, parent: &str) -> Result<(), TicketError> {
        validate_parent(&self.conn, child, parent)
    }

    /// [`Store::parent_check`] for a mirror IMPORT (TCK-0132): tombstoned
    /// endpoints are accepted (soft delete keeps edges, and a pull may land
    /// a `deleted:` before the edge), so pull order never matters. Self,
    /// foreign, unknown and cycle stay refused.
    pub fn parent_check_imported(&self, child: &str, parent: &str) -> Result<(), TicketError> {
        validate_parent_with(&self.conn, child, parent, true)
    }

    /// [`Store::parent_set`] for a mirror import: the
    /// [`Store::parent_check_imported`] rules, and setting the current
    /// parent again is a no-op (never the duplicate Conflict).
    pub fn parent_set_imported(&self, child: &str, parent: &str) -> Result<(), TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            if parent_of(conn, child)?.as_deref() == Some(parent) {
                return Ok(());
            }
            validate_parent_with(conn, child, parent, true)?;
            conn.execute(
                "INSERT INTO parents (child, parent) VALUES (?1, ?2) \
                 ON CONFLICT(child) DO UPDATE SET parent = excluded.parent",
                params![child, parent],
            )?;
            Ok(())
        })();
        self.finish_tx(result)
    }

    /// Clear `child`'s parent for a mirror import, idempotently.
    pub fn parent_clear_imported(&self, child: &str) -> Result<(), TicketError> {
        self.conn
            .execute("DELETE FROM parents WHERE child = ?1", params![child])?;
        Ok(())
    }

    /// Validate a parent for a ticket that does not exist yet (`task new
    /// --parent`): same project as `shortcode`, exists, live. A new ticket
    /// cannot close a cycle.
    pub fn parent_check_new(&self, shortcode: &str, parent: &str) -> Result<(), TicketError> {
        if shortcode_prefix(parent) != Some(shortcode) {
            return Err(cross_project_error(parent, shortcode));
        }
        let ticket = require_ticket(&self.conn, parent)?;
        if ticket.deleted_at.is_some() {
            return Err(deleted_link_error(parent, &ticket));
        }
        Ok(())
    }

    /// Every child of `parent` (tombstoned ones included, flagged), `(created_at, id)`
    /// order — the derived `children` view.
    pub fn children_of(&self, parent: &str) -> Result<Vec<ChildEntry>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.title, t.status, t.deleted_at IS NOT NULL \
             FROM parents p JOIN tickets t ON t.id = p.child \
             WHERE p.parent = ?1 ORDER BY t.created_at, t.id",
        )?;
        let rows = stmt
            .query_map([parent], |row| {
                Ok(ChildEntry {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    status: row.get(2)?,
                    deleted: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Record the `parent:` value just written to `ticket`'s ticket.md
    /// (TCK-0116 mirror bookkeeping; `None` = the bare line).
    pub fn mirror_parent_record(
        &self,
        ticket: &str,
        parent: Option<&str>,
    ) -> Result<(), TicketError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO mirror_parents (ticket, parent) VALUES (?1, ?2)",
            params![ticket, parent.unwrap_or("")],
        )?;
        Ok(())
    }

    /// The `parent:` value last written to `ticket`'s ticket.md: `None`
    /// when nothing was recorded (a pre-v10 generation, an adopted file),
    /// `Some(None)` for a bare line, `Some(Some(id))` otherwise.
    pub fn mirror_parent_generated(
        &self,
        ticket: &str,
    ) -> Result<Option<Option<String>>, TicketError> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT parent FROM mirror_parents WHERE ticket = ?1",
                [ticket],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value.map(|parent| (!parent.is_empty()).then_some(parent)))
    }

    /// The parent's row facts plus its live children's statuses — the
    /// status rule's snapshot. `None` when the parent row does not exist.
    pub fn parent_family(&self, parent: &str) -> Result<Option<ParentFamily>, TicketError> {
        let head: Option<(String, bool)> = self
            .conn
            .query_row(
                "SELECT status, deleted_at IS NULL FROM tickets WHERE id = ?1",
                [parent],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((parent_status, parent_live)) = head else {
            return Ok(None);
        };
        let children = self
            .children_of(parent)?
            .into_iter()
            .filter(|child| !child.deleted)
            .map(|child| (child.id, child.status))
            .collect();
        Ok(Some(ParentFamily {
            parent: parent.to_string(),
            parent_status,
            parent_live,
            children,
        }))
    }
}

/// The stored parent of `child`, inside any transaction.
pub(super) fn parent_of(conn: &Connection, child: &str) -> Result<Option<String>, TicketError> {
    Ok(conn
        .query_row(
            "SELECT parent FROM parents WHERE child = ?1",
            [child],
            |row| row.get::<_, String>(0),
        )
        .optional()?)
}

/// The set/replace, inside the caller's `BEGIN IMMEDIATE`.
pub(super) fn parent_set_tx(
    conn: &Connection,
    child: &str,
    parent: &str,
) -> Result<LinkChange, TicketError> {
    let current = parent_of(conn, child)?;
    if current.as_deref() == Some(parent) {
        // Validation order: the existence/live checks still answer first
        // for a bad child (the blocks rule), then the duplicate.
        validate_endpoints(conn, child, parent)?;
        return Err(duplicate_link_error(child, LinkKind::Parent, parent));
    }
    validate_parent(conn, child, parent)?;
    conn.execute(
        "INSERT INTO parents (child, parent) VALUES (?1, ?2) \
         ON CONFLICT(child) DO UPDATE SET parent = excluded.parent",
        params![child, parent],
    )?;
    Ok(LinkChange {
        from: child.to_string(),
        kind: LinkKind::Parent,
        to: parent.to_string(),
        cycle: None,
        replaced: current,
    })
}

/// Endpoint checks shared with `blocks` (fixed order): child exists → child
/// live → not self → same project → parent exists → parent live.
fn validate_endpoints(conn: &Connection, child: &str, parent: &str) -> Result<(), TicketError> {
    validate_endpoints_with(conn, child, parent, false)
}

/// [`validate_endpoints`], with the two live checks skipped when
/// `allow_tombstones` (the mirror import's relaxation, TCK-0132).
fn validate_endpoints_with(
    conn: &Connection,
    child: &str,
    parent: &str,
    allow_tombstones: bool,
) -> Result<(), TicketError> {
    let child_ticket = require_ticket(conn, child)?;
    if child_ticket.deleted_at.is_some() && !allow_tombstones {
        return Err(deleted_link_error(child, &child_ticket));
    }
    if child == parent {
        return Err(self_link_error(child));
    }
    if let Some(prefix) = shortcode_prefix(&child_ticket.id) {
        if shortcode_prefix(parent) != Some(prefix) {
            return Err(cross_project_error(parent, prefix));
        }
    }
    let parent_ticket = require_ticket(conn, parent)?;
    if parent_ticket.deleted_at.is_some() && !allow_tombstones {
        return Err(deleted_link_error(parent, &parent_ticket));
    }
    Ok(())
}

/// [`validate_endpoints`] plus the cycle refusal: walking up from `parent`
/// through stored parents must never reach `child`. The walk is a linked
/// list (one parent per ticket); the visited set bounds a pre-existing
/// cycle (only a hand-seeded database could hold one).
fn validate_parent(conn: &Connection, child: &str, parent: &str) -> Result<(), TicketError> {
    validate_parent_with(conn, child, parent, false)
}

/// [`validate_parent`] with the import's tombstone relaxation switch.
fn validate_parent_with(
    conn: &Connection,
    child: &str,
    parent: &str,
    allow_tombstones: bool,
) -> Result<(), TicketError> {
    validate_endpoints_with(conn, child, parent, allow_tombstones)?;
    let mut path = vec![child.to_string(), parent.to_string()];
    let mut visited: HashSet<String> = HashSet::new();
    visited.insert(parent.to_string());
    let mut current = parent.to_string();
    while let Some(next) = parent_of(conn, &current)? {
        path.push(next.clone());
        if next == child {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "cannot make {parent} the parent of {child}: it would close a parent \
                     cycle {} — parents form a tree (remove a parent link first)",
                    path.join(" → ")
                ),
            )
            .with_details(serde_json::json!({
                "child": child,
                "parent": parent,
                "cycle": path,
            })));
        }
        if !visited.insert(next.clone()) {
            break;
        }
        current = next;
    }
    Ok(())
}
