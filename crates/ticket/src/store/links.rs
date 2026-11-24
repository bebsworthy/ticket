//! Link storage ops (TCK-0007, SPEC §4.4): `blocks` edges stored once on
//! the *blocking* ticket (the `blocked-by` CLI spelling is pure sugar that
//! inserts the reversed edge — one table, two views), `related` symmetric
//! and normalized so `a < b` lexicographically at insert. TCK-0116's
//! `parent` kind dispatches to `store/parents.rs` (one parent per ticket,
//! stored on the child, cycles refused).
//!
//! **Invariance (TCK-0005, MUST hold): link mutations never touch the
//! ticket row.** `link_add`/`link_remove` only INSERT/DELETE rows in
//! `blocks`/`related` — no `modified_at` bump, no hash/revision recompute;
//! links live outside the revision scope. Pinned by tests here.
//!
//! Validation (TCK-0007 spec): both ids exist in this project and are not
//! deleted (a tombstoned target errors with a `--all`/restore hint),
//! `A != B`, no duplicate edge — including a duplicate `related` asked with
//! reversed arguments (normalization makes it the same row). Soft delete
//! keeps links; purge removes them (TCK-0004 cascades, re-verified here).
//!
//! **Cycles** in `blocks` are permitted but detected (SPEC §4.4): after any
//! `blocks` insert, a DFS from the new edge's head searches for its tail; a
//! hit means the new edge closed a cycle. Bounded by the node count (each
//! node enters the visited set at most once) — no infinite loops, and
//! trivial at personal scale. Never an error: the caller appends the
//! warning line.

use std::collections::HashSet;

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{ErrorKind, TicketError};
use crate::model::Ticket;

use super::tickets::require_ticket;
use super::Store;

/// The three CLI link kinds (SPEC §4.4 table, §6 spelling — hyphenated).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// This ticket blocks the other: stored `(id, other)`.
    Blocks,
    /// The other ticket blocks this one: sugar inserting `(other, id)`.
    BlockedBy,
    /// Loose association: stored normalized `(min, max)`.
    Related,
    /// TCK-0116: OTHER is this ticket's parent — stored once on the child
    /// in the `parents` table (`store/parents.rs`); `children` is derived.
    Parent,
}

impl LinkKind {
    /// The `|`-joined name list used in error messages and help text.
    pub const NAMES: &str = "blocks|blocked-by|related|parent";

    /// The command/JSON spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            LinkKind::Blocks => "blocks",
            LinkKind::BlockedBy => "blocked-by",
            LinkKind::Related => "related",
            LinkKind::Parent => "parent",
        }
    }

    /// Parse one kind name (case-sensitive, like every other enum here).
    pub fn parse(kind: &str) -> Option<LinkKind> {
        match kind {
            "blocks" => Some(LinkKind::Blocks),
            "blocked-by" => Some(LinkKind::BlockedBy),
            "related" => Some(LinkKind::Related),
            "parent" => Some(LinkKind::Parent),
            _ => None,
        }
    }

    /// The kind as it exists in storage — `blocked-by` is derived sugar and
    /// never stored, so an edge inserted via it reports `blocks`.
    pub fn stored(self) -> LinkKind {
        match self {
            LinkKind::BlockedBy => LinkKind::Blocks,
            other => other,
        }
    }
}

/// A completed link mutation, expressed in **stored-edge terms**: `from` is
/// the stored tail (the blocker, the lower id of a `related` pair, or the
/// child of a `parent` edge), `to` the stored head (the parent, for
/// `parent`). The mutation output renders exactly these, so the two
/// sugar spellings of one edge print identical summaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkChange {
    /// Stored edge tail: the blocker, or the lower id of a `related` pair.
    pub from: String,
    /// The stored kind — `Blocks`, `Related` or `Parent` (see
    /// [`LinkKind::stored`]). This is the `kind` the JSON payload carries.
    pub kind: LinkKind,
    /// Stored edge head: the blocked ticket, or the higher id.
    pub to: String,
    /// When a `blocks` add closed a cycle: the path, first == last id
    /// (rotated to start at its lexicographically smallest id — the spec's
    /// `TCK-0001 → TCK-0004 → TCK-0001` shape). Always `None` for removes
    /// and `related` (and for `parent`, whose cycles are refused).
    pub cycle: Option<Vec<String>>,
    /// TCK-0116: the parent a `parent` add replaced (one parent per
    /// ticket). Always `None` for the other kinds and for removes.
    pub replaced: Option<String>,
}

/// One `{id, title}` row of the `task <ID> links` view (titles inline so
/// agents don't re-fetch — TCK-0007 spec).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkEntry {
    pub id: String,
    pub title: String,
}

/// The link lists of the `links` view, with titles joined in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkEntries {
    pub blocks: Vec<LinkEntry>,
    pub blocked_by: Vec<LinkEntry>,
    pub related: Vec<LinkEntry>,
    /// TCK-0116: the stored parent (tombstoned parents included — soft
    /// delete keeps links), with its status.
    pub parent: Option<super::parents::ChildEntry>,
    /// TCK-0116: the derived LIVE children, `(created_at, id)` order (tombstoned
    /// children keep their edge but leave every view and count).
    pub children: Vec<super::parents::ChildEntry>,
}

impl LinkEntries {
    /// `(closed, total)` over the live children — the `k/n done` count.
    pub fn children_done(&self) -> (usize, usize) {
        let closed = self
            .children
            .iter()
            .filter(|child| {
                crate::model::TicketStatus::parse(&child.status).is_some_and(|s| s.is_closed())
            })
            .count();
        (closed, self.children.len())
    }
}

/// The report of a blocker or a child ([`Store::linked_reports`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedReport {
    pub id: String,
    pub title: String,
    pub status: String,
    pub report: String,
}

impl Store {
    /// Insert one link edge (TCK-0007 spec storage rules). `blocked-by` on
    /// `id` inserts `(other, id)`; `related` normalizes to `(min, max)`.
    /// Runs in one `BEGIN IMMEDIATE` transaction and never touches the
    /// ticket row (TCK-0005 invariance). A `blocks` edge that closes a
    /// cycle is still inserted — cycles are permitted — and the cycle path
    /// is returned in [`LinkChange::cycle`] for the warning line.
    pub fn link_add(
        &self,
        id: &str,
        kind: LinkKind,
        other: &str,
    ) -> Result<LinkChange, TicketError> {
        if kind == LinkKind::Parent {
            return self.parent_set(id, other);
        }
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = link_add_tx(conn, id, kind, other);
        self.finish_tx(result)
    }

    /// Remove one link edge. The sugar direction finds the stored edge:
    /// `A link remove blocked-by B` removes the `(B, A)` row; `related`
    /// removal normalizes before lookup. A missing edge is a NotFound
    /// naming it. Never touches the ticket row.
    pub fn link_remove(
        &self,
        id: &str,
        kind: LinkKind,
        other: &str,
    ) -> Result<LinkChange, TicketError> {
        if kind == LinkKind::Parent {
            return self.parent_clear(id, other);
        }
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = link_remove_tx(conn, id, kind, other);
        self.finish_tx(result)
    }

    /// Validate one link target a mirror import would ADD (TCK-0132,
    /// before any field applies): the link-add order minus the live-target
    /// checks — not a self-link, same project, the target exists. Soft
    /// delete keeps edges, and a pull may land a target's `deleted:` before
    /// this edge, so a tombstoned endpoint is accepted on import (`link
    /// add` stays strict).
    pub fn link_import_check(&self, id: &str, other: &str) -> Result<(), TicketError> {
        let conn = &self.conn;
        let from_ticket = require_ticket(conn, id)?;
        if id == other {
            return Err(self_link_error(id));
        }
        if let Some(prefix) = shortcode_prefix(&from_ticket.id) {
            if shortcode_prefix(other) != Some(prefix) {
                return Err(cross_project_error(other, prefix));
            }
        }
        require_ticket(conn, other)?;
        Ok(())
    }

    /// Insert one imported edge, idempotently (TCK-0132): an edge that
    /// already exists is a no-op, never the duplicate Conflict. The caller
    /// validated with [`Store::link_import_check`]. Returns the cycle a new
    /// `blocks` edge closed (cycles stay permitted — the import note
    /// carries the path). Never touches the ticket rows.
    pub fn link_import(
        &self,
        id: &str,
        kind: LinkKind,
        other: &str,
    ) -> Result<Option<Vec<String>>, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let (from, to, stored_kind) = stored_edge(id, kind, other);
            if stored_kind == LinkKind::Related {
                conn.execute(
                    "INSERT OR IGNORE INTO related (a, b) VALUES (?1, ?2)",
                    params![from, to],
                )?;
                Ok(None)
            } else {
                let inserted = conn.execute(
                    "INSERT OR IGNORE INTO blocks (blocker, blocked) VALUES (?1, ?2)",
                    params![from, to],
                )?;
                if inserted == 0 {
                    return Ok(None);
                }
                blocks_cycle(conn, &from, &to)
            }
        })();
        self.finish_tx(result)
    }

    /// Remove one imported edge, idempotently (TCK-0132): a missing edge
    /// is a no-op, never the "no such link" NotFound. Returns whether a
    /// row went.
    pub fn link_unimport(
        &self,
        id: &str,
        kind: LinkKind,
        other: &str,
    ) -> Result<bool, TicketError> {
        let (from, to, stored_kind) = stored_edge(id, kind, other);
        let removed = if stored_kind == LinkKind::Related {
            self.conn.execute(
                "DELETE FROM related WHERE a = ?1 AND b = ?2",
                params![from, to],
            )?
        } else {
            self.conn.execute(
                "DELETE FROM blocks WHERE blocker = ?1 AND blocked = ?2",
                params![from, to],
            )?
        };
        Ok(removed > 0)
    }

    /// The `task <ID> links` view data: the three lists with each target's
    /// title joined in (titles come from the ticket rows; a soft-deleted
    /// target keeps its row and therefore its title — soft delete keeps
    /// links, TCK-0004). Ordered by id within each list.
    pub fn ticket_link_entries(&self, id: &str) -> Result<LinkEntries, TicketError> {
        let conn = &self.conn;
        let blocks = link_entries(
            conn,
            "SELECT b.blocked, t.title FROM blocks b JOIN tickets t ON t.id = b.blocked \
             WHERE b.blocker = ?1 ORDER BY b.blocked",
            id,
        )?;
        let blocked_by = link_entries(
            conn,
            "SELECT b.blocker, t.title FROM blocks b JOIN tickets t ON t.id = b.blocker \
             WHERE b.blocked = ?1 ORDER BY b.blocker",
            id,
        )?;
        let related = link_entries(
            conn,
            "SELECT CASE WHEN r.a = ?1 THEN r.b ELSE r.a END AS other, t.title \
             FROM related r JOIN tickets t ON t.id = other WHERE r.a = ?1 OR r.b = ?1 \
             ORDER BY other",
            id,
        )?;
        let parent = match super::parents::parent_of(conn, id)? {
            Some(parent) => conn
                .query_row(
                    "SELECT id, title, status, deleted_at IS NOT NULL FROM tickets WHERE id = ?1",
                    [&parent],
                    |row| {
                        Ok(super::parents::ChildEntry {
                            id: row.get(0)?,
                            title: row.get(1)?,
                            status: row.get(2)?,
                            deleted: row.get(3)?,
                        })
                    },
                )
                .optional()?,
            None => None,
        };
        let children = self
            .children_of(id)?
            .into_iter()
            .filter(|child| !child.deleted)
            .collect();
        Ok(LinkEntries {
            blocks,
            blocked_by,
            related,
            parent,
            children,
        })
    }

    /// The reports of `id`'s live blockers (id order, closed ones included),
    /// then of its live children (`(created_at, id)` order), for `brief`
    /// (TCK-3ejs). Tickets without a report are left out; a blocker that is
    /// also a child is a blocker.
    pub fn linked_reports(&self, id: &str) -> Result<Vec<LinkedReport>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.title, t.status, t.report \
             FROM (SELECT linked, MIN(child) AS child FROM \
              (SELECT blocker AS linked, 0 AS child FROM blocks WHERE blocked = ?1 \
               UNION ALL SELECT child, 1 FROM parents WHERE parent = ?1) GROUP BY linked) l \
             JOIN tickets t ON t.id = l.linked \
             WHERE t.deleted_at IS NULL AND t.report <> '' \
             ORDER BY l.child, CASE l.child WHEN 1 THEN t.created_at END, t.id",
        )?;
        let rows = stmt
            .query_map([id], |row| {
                Ok(LinkedReport {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    status: row.get(2)?,
                    report: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The transitive blocked-by chain (TCK-0028, `GET /api/tasks/:id/chain`):
    /// the first-found DFS path over `blocked-by` edges, as blocker ids from
    /// the ticket's DIRECT blocker up to the terminal root (a ticket nothing
    /// else unvisited blocks). Traversal semantics mirror [`blocks_cycle`]'s
    /// DFS — neighbors expand in ascending id order (deterministic first
    /// path) and each node enters the visited set at most once, so a cycle
    /// ends the path at its last first-seen node instead of looping. Empty
    /// when the ticket is (transitively) unblocked; `related` edges and
    /// tombstones are irrelevant here (soft delete keeps links, TCK-0004).
    /// The id itself must exist ([`super::tickets::require_ticket`]'s
    /// NotFound otherwise); it is never part of the returned path.
    pub fn ticket_blocked_chain(&self, id: &str) -> Result<Vec<String>, TicketError> {
        let conn = &self.conn;
        super::tickets::require_ticket(conn, id)?;
        let mut path = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        visited.insert(id.to_string());
        chain_descend(conn, id, &mut path, &mut visited)?;
        Ok(path)
    }
}

// --- transaction bodies ------------------------------------------------------

/// The insert, inside the caller's `BEGIN IMMEDIATE`. Validation order is
/// fixed and pinned by tests: from-id exists → from not deleted → not a
/// self-link → other's shortcode prefix (cross-project) → other exists →
/// other not deleted → no duplicate → INSERT → cycle DFS for blocks.
fn link_add_tx(
    conn: &Connection,
    id: &str,
    kind: LinkKind,
    other: &str,
) -> Result<LinkChange, TicketError> {
    let from_ticket = require_ticket(conn, id)?;
    if from_ticket.deleted_at.is_some() {
        return Err(deleted_link_error(id, &from_ticket));
    }
    if id == other {
        return Err(self_link_error(id));
    }
    // Cross-project guard (journal pointer): ids carry the shortcode, so an
    // OTHER-ID with a different prefix cannot exist here. The prefix is
    // derived from the from-ticket's own id (every id in one database
    // shares it); a from-id without a parseable prefix skips the guard and
    // lets the existence check answer.
    if let Some(prefix) = shortcode_prefix(&from_ticket.id) {
        if shortcode_prefix(other) != Some(prefix) {
            return Err(cross_project_error(other, prefix));
        }
    }
    let other_ticket = require_ticket(conn, other)?;
    if other_ticket.deleted_at.is_some() {
        return Err(deleted_link_error(other, &other_ticket));
    }

    let (from, to, stored_kind) = stored_edge(id, kind, other);
    if stored_kind == LinkKind::Related {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM related WHERE a = ?1 AND b = ?2)",
            params![from, to],
            |row| row.get(0),
        )?;
        if exists {
            return Err(duplicate_link_error(&from, stored_kind, &to));
        }
        conn.execute(
            "INSERT INTO related (a, b) VALUES (?1, ?2)",
            params![from, to],
        )?;
    } else {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM blocks WHERE blocker = ?1 AND blocked = ?2)",
            params![from, to],
            |row| row.get(0),
        )?;
        if exists {
            return Err(duplicate_link_error(&from, stored_kind, &to));
        }
        conn.execute(
            "INSERT INTO blocks (blocker, blocked) VALUES (?1, ?2)",
            params![from, to],
        )?;
    }

    let cycle = if stored_kind == LinkKind::Blocks {
        blocks_cycle(conn, &from, &to)?
    } else {
        None
    };
    Ok(LinkChange {
        from,
        kind: stored_kind,
        to,
        cycle,
        replaced: None,
    })
}

/// The delete, inside the caller's `BEGIN IMMEDIATE`. Only the from-id's
/// existence is required (tombstones may have their links removed —
/// removing is cleanup, not linking; the edge itself implies both endpoints
/// exist). A missing edge errors naming it, phrased exactly as asked.
fn link_remove_tx(
    conn: &Connection,
    id: &str,
    kind: LinkKind,
    other: &str,
) -> Result<LinkChange, TicketError> {
    require_ticket(conn, id)?;
    let (from, to, stored_kind) = stored_edge(id, kind, other);
    let removed = if stored_kind == LinkKind::Related {
        conn.execute(
            "DELETE FROM related WHERE a = ?1 AND b = ?2",
            params![from, to],
        )?
    } else {
        conn.execute(
            "DELETE FROM blocks WHERE blocker = ?1 AND blocked = ?2",
            params![from, to],
        )?
    };
    if removed == 0 {
        return Err(no_such_link_error(id, kind, other));
    }
    Ok(LinkChange {
        from,
        kind: stored_kind,
        to,
        cycle: None,
        replaced: None,
    })
}

/// Map `(id, kind, other)` onto the stored edge: `blocks` keeps the ask
/// order, `blocked-by` reverses it, `related` normalizes to `(min, max)`
/// lexicographically. The returned kind is always the storable one.
fn stored_edge(id: &str, kind: LinkKind, other: &str) -> (String, String, LinkKind) {
    let stored_kind = kind.stored();
    match kind {
        LinkKind::Blocks => (id.to_string(), other.to_string(), stored_kind),
        LinkKind::BlockedBy => (other.to_string(), id.to_string(), stored_kind),
        LinkKind::Parent => (id.to_string(), other.to_string(), stored_kind),
        LinkKind::Related => {
            if id < other {
                (id.to_string(), other.to_string(), stored_kind)
            } else {
                (other.to_string(), id.to_string(), stored_kind)
            }
        }
    }
}

/// After inserting the `blocks` edge `tail → head`: DFS from `head` over
/// blocker→blocked edges, searching for `tail`. Found ⇒ the new edge closed
/// the cycle `tail → head → … → tail`; returns it rotated to start at its
/// lexicographically smallest id (deterministic regardless of which edge of
/// the cycle was added last, and the shape of the spec's example). Each
/// node is visited at most once — bounded by the node count.
fn blocks_cycle(
    conn: &Connection,
    tail: &str,
    head: &str,
) -> Result<Option<Vec<String>>, TicketError> {
    let mut path = vec![head.to_string()];
    let mut visited: HashSet<String> = HashSet::new();
    if reaches(conn, head, tail, &mut path, &mut visited)? {
        let mut cycle = Vec::with_capacity(path.len() + 1);
        cycle.push(tail.to_string());
        cycle.append(&mut path);
        Ok(Some(rotated_to_smallest(&cycle)))
    } else {
        Ok(None)
    }
}

/// DFS: can `target` be reached from `start` over `blocks` edges? `path`
/// accumulates the route (starting with the DFS root, which the caller has
/// already pushed) and ends at `target` on success. Neighbors expand in
/// ascending id order, so the found path is deterministic.
///
/// Iterative (Run 3, same defect class as the chain-walk fix): the old
/// recursive form overflowed the tokio worker's 2 MB stack when the DFS
/// route itself was deep — a cycle-closing add over a ~2500-deep chain
/// aborted the whole `ticket serve` process. The explicit frame stack
/// keeps the exact recursive semantics: same target-before-visited gate
/// per candidate, same ascending neighbor order, same first-found path,
/// same `path` push/pop bookkeeping.
fn reaches(
    conn: &Connection,
    start: &str,
    target: &str,
    path: &mut Vec<String>,
    visited: &mut HashSet<String>,
) -> Result<bool, TicketError> {
    if start == target {
        return Ok(true);
    }
    if !visited.insert(start.to_string()) {
        return Ok(false);
    }
    // Each frame: an expanded node (already target-checked and
    // visited-marked) plus its not-yet-tried neighbors.
    let mut stack: Vec<(String, std::vec::IntoIter<String>)> = Vec::new();
    stack.push((
        start.to_string(),
        blocked_neighbors(conn, start)?.into_iter(),
    ));
    loop {
        // The next candidate: the top frame's next neighbor, popping
        // exhausted frames (each popped node leaves `path`, exactly where
        // the recursive form's parent popped it).
        let mut candidate = None;
        while let Some(frame) = stack.last_mut() {
            if let Some(next) = frame.1.next() {
                candidate = Some(next);
                break;
            }
            stack.pop();
            path.pop();
        }
        let Some(next) = candidate else {
            return Ok(false);
        };
        path.push(next.clone());
        // The recursive entry gate, verbatim: target wins even if already
        // visited; a visited non-target is a dead candidate.
        if next == target {
            return Ok(true);
        }
        if visited.insert(next.clone()) {
            let neighbors = blocked_neighbors(conn, &next)?;
            stack.push((next, neighbors.into_iter()));
        } else {
            path.pop();
        }
    }
}

/// The `blocks` out-edges of `node` (what it blocks), ascending id order —
/// the deterministic DFS neighbor rule shared by [`reaches`].
fn blocked_neighbors(conn: &Connection, node: &str) -> Result<Vec<String>, TicketError> {
    let mut stmt =
        conn.prepare("SELECT blocked FROM blocks WHERE blocker = ?1 ORDER BY blocked")?;
    let neighbors: Vec<String> = stmt
        .query_map([node], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(neighbors)
}

/// The chain walk ([`Store::ticket_blocked_chain`]): from `start`, append
/// the current node's first unvisited blocker (ascending id order — the
/// deterministic first-found path, like [`reaches`]) and step into it; a
/// node whose blockers are all visited — none at all, or only cycle
/// members — terminates the chain. Because `visited` is shared and only
/// grows, the first branch always terminates somewhere, which is why the
/// walk needs no backtracking — and, being a pure tail step, no recursion:
/// it runs as a plain loop (one stack frame regardless of depth). The old
/// recursive form overflowed the tokio worker's 2 MB stack at ~1450 chain
/// links and aborted the whole `ticket serve` process (TCK-0028 Run 3,
/// F1); iteration is semantics-identical: same neighbor order, same
/// first-found path, same cycle safety.
fn chain_descend(
    conn: &Connection,
    start: &str,
    path: &mut Vec<String>,
    visited: &mut HashSet<String>,
) -> Result<(), TicketError> {
    let mut current = start.to_string();
    loop {
        let mut stmt =
            conn.prepare("SELECT blocker FROM blocks WHERE blocked = ?1 ORDER BY blocker")?;
        let blockers: Vec<String> = stmt
            .query_map(params![current], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // The first blocker not yet on the path/visited set — the very
        // node the recursive form recursed into; already-visited blockers
        // (the ask ticket, cycle members) are skipped exactly as before.
        let Some(next) = blockers
            .into_iter()
            .find(|blocker| visited.insert(blocker.clone()))
        else {
            return Ok(());
        };
        path.push(next.clone());
        current = next;
    }
}

/// Rotate a cycle (`cycle[0] == cycle[last]`) so it starts (and ends) at
/// its lexicographically smallest member.
fn rotated_to_smallest(cycle: &[String]) -> Vec<String> {
    let ring = &cycle[..cycle.len().saturating_sub(1)];
    if ring.is_empty() {
        return cycle.to_vec();
    }
    let mut smallest = 0;
    for (index, id) in ring.iter().enumerate() {
        if *id < ring[smallest] {
            smallest = index;
        }
    }
    let mut rotated: Vec<String> = ring[smallest..].to_vec();
    rotated.extend_from_slice(&ring[..smallest]);
    rotated.push(ring[smallest].clone());
    rotated
}

/// Run one `links`-view JOIN, mapping rows onto [`LinkEntry`].
fn link_entries(conn: &Connection, sql: &str, id: &str) -> Result<Vec<LinkEntry>, TicketError> {
    let mut stmt = conn.prepare(sql)?;
    let entries = stmt
        .query_map([id], |row| {
            Ok(LinkEntry {
                id: row.get(0)?,
                title: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(entries)
}

// --- validation ----------------------------------------------------------------

/// The shortcode prefix of a ticket id (`TCK-k3v9` / `TCK-0042` → `TCK`):
/// everything before the LAST `-` (TCK-0128: suffixes are hash or digits,
/// never containing `-`). `None` without a `-` (only possible in
/// hand-seeded test rows).
pub(super) fn shortcode_prefix(id: &str) -> Option<&str> {
    crate::ids::split(id).map(|(prefix, _)| prefix)
}

/// "Cannot link to/from a soft-deleted ticket" — with the `--all`/restore
/// hint the TCK-0007 spec requires.
pub(super) fn deleted_link_error(id: &str, ticket: &Ticket) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "cannot link to deleted ticket {id} (deleted at {}) — restore it first \
             (`ticket task {id} restore`), or list deleted tickets with `ticket list --all`",
            ticket.deleted_at.as_deref().unwrap_or_default()
        ),
    )
    .with_details(serde_json::json!({ "ticket": id, "deleted_at": ticket.deleted_at }))
}

/// `A != B` (SPEC §4.4/TCK-0007 spec validation list).
pub(super) fn self_link_error(id: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!("cannot link ticket {id} to itself — link targets must be other tickets"),
    )
    .with_details(serde_json::json!({ "ticket": id }))
}

/// An OTHER-ID whose shortcode prefix is not this project's (includes
/// prefix-less junk, which cannot be a ticket id here). Invalid, not
/// NotFound: the id is (probably) real somewhere else — a project mix-up,
/// not a missing row (journal pointer: kind choice logged in TCK-0007).
pub(super) fn cross_project_error(other: &str, prefix: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "cannot link across projects: {other} is not a {prefix} ticket (ids carry their \
             project's shortcode) — run the link command inside the project that owns {other}, \
             or check the id"
        ),
    )
    .with_details(serde_json::json!({ "other": other, "project_prefix": prefix }))
}

/// The same edge asked twice (a `related` duplicate asked with reversed
/// arguments normalizes onto the stored row and lands here too).
pub(super) fn duplicate_link_error(from: &str, kind: LinkKind, to: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Conflict,
        format!(
            "link already exists: {from} {} {to} — remove it first if you want to change it",
            kind.as_str()
        ),
    )
    .with_details(serde_json::json!({ "from": from, "kind": kind.as_str(), "to": to }))
}

/// Removing an edge that does not exist — names the edge exactly as the
/// caller asked it (for `blocked-by` that phrasing IS the edge, derived).
pub(super) fn no_such_link_error(id: &str, kind: LinkKind, other: &str) -> TicketError {
    TicketError::new(
        ErrorKind::NotFound,
        format!(
            "no such link: {id} {} {other} — nothing to remove",
            kind.as_str()
        ),
    )
    .with_details(serde_json::json!({ "from": id, "kind": kind.as_str(), "to": other }))
}

/// The shared invalid-kind error — also used by the CLI layer's kind
/// parsing so the message has one source (the `invalid_status` pattern).
pub fn invalid_link_kind(kind: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "invalid link kind {kind:?}: must be one of {}",
            LinkKind::NAMES
        ),
    )
    .with_details(serde_json::json!({ "kind": kind, "valid": LinkKind::NAMES }))
}
