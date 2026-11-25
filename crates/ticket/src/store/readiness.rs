//! Readiness (TCK-sc5p, SPEC §4.4): the ONE rule for "can this ticket start
//! now?", shared by `next`, `next --stream`, `stream`, `ready` and the web
//! UI's Ready filter and marks (and the advice on a ticket that starts
//! blocked).
//!
//! A ticket is **ready** when it is open and live and [`NOT_READY_SQL`] has
//! no row for it. Every row is one reason:
//!
//! - a live ticket in an open status blocks it — all blockers must be
//!   closed; direct edges only, a blocker's own blockers do not count;
//! - such a ticket blocks an open, live **ancestor** of it (`parent`, any
//!   depth), unless the blocker is itself a descendant of that ancestor: a
//!   parent blocked by its own children must not stop the children;
//! - it has an open `blocking` question of its own (q-m2as7pr) — other
//!   questions, and answered ones, do not count;
//! - it has an assignee, unless the claim's lease expired (TCK-6whs).
//!
//! The rows are set-based SQL, so a list filter reuses them
//! ([`ready_clause`]).

use std::collections::HashMap;
use std::fmt;

use rusqlite::{named_params, Connection};
use serde_json::{json, Value};

use crate::clock::now_utc;
use crate::error::TicketError;

use super::Store;

/// `(ticket, kind, ref, via)`: one row per reason an open, live ticket is
/// not ready. `kind` is `blocked` (`ref` the blocker, `via` the blocked
/// ancestor or NULL), `question` (`ref` the question) or `assigned` (`ref`
/// the holder, `via` the end of its lease or NULL). `:now` is the moment a
/// lease is judged at. An inherited blocker may repeat a direct one; [`reasons`]
/// keeps one.
pub(super) const NOT_READY_SQL: &str = "\
    WITH RECURSIVE \
    open_tickets(id, assignee, until) AS (SELECT id, assignee, lease_expires_at FROM tickets \
     WHERE deleted_at IS NULL AND status IN ('idea','backlog','todo','doing')), \
    open_blocks(blocked, blocker) AS (SELECT b.blocked, b.blocker FROM blocks b \
     JOIN open_tickets t ON t.id = b.blocker), \
    family(ancestor, ticket) AS (\
     SELECT p.parent, p.child FROM parents p \
      WHERE p.parent IN (SELECT blocked FROM open_blocks) \
     UNION \
     SELECT f.ancestor, p.child FROM family f JOIN parents p ON p.parent = f.ticket), \
    reasons(ticket, kind, ref, via) AS (\
     SELECT blocked, 'blocked', blocker, NULL FROM open_blocks \
     UNION ALL \
     SELECT f.ticket, 'blocked', b.blocker, f.ancestor FROM family f \
      JOIN open_tickets a ON a.id = f.ancestor \
      JOIN open_blocks b ON b.blocked = f.ancestor \
      WHERE (f.ancestor, b.blocker) NOT IN (SELECT ancestor, ticket FROM family) \
     UNION ALL \
     SELECT ticket, 'question', id, NULL FROM questions \
      WHERE status = 'open' AND blocking = 1 \
     UNION ALL \
     SELECT id, 'assigned', assignee, until FROM open_tickets \
      WHERE assignee IS NOT NULL AND (until IS NULL OR until > :now)) \
    SELECT r.ticket, r.kind, r.ref, r.via FROM reasons r \
     JOIN open_tickets t ON t.id = r.ticket";

/// The rule as a WHERE clause on `tickets` (TCK-p3gf): open, live and
/// without a row in [`NOT_READY_SQL`]. `now` is the placeholder of its moment.
pub(super) fn ready_clause(now: &str) -> String {
    format!(
        "status IN ('idea','backlog','todo','doing') AND deleted_at IS NULL \
         AND id NOT IN (SELECT ticket FROM ({}))",
        NOT_READY_SQL.replace(":now", now)
    )
}

/// One reason a ticket is not ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotReady {
    /// `blocker` is open; `via` is the ancestor it blocks (`None`: the
    /// ticket itself).
    Blocked {
        blocker: String,
        via: Option<String>,
    },
    /// An open blocking question.
    Question { question: String },
    /// Someone holds it, until `expires_at` when under a lease.
    Assigned {
        assignee: String,
        expires_at: Option<String>,
    },
}

impl NotReady {
    /// The wire shape, tagged by `kind`.
    pub fn json(&self) -> Value {
        match self {
            NotReady::Blocked { blocker, via } => {
                json!({ "kind": "blocked", "blocker": blocker, "via": via })
            }
            NotReady::Question { question } => {
                json!({ "kind": "question", "question": question })
            }
            NotReady::Assigned {
                assignee,
                expires_at: None,
            } => json!({ "kind": "assigned", "assignee": assignee }),
            NotReady::Assigned {
                assignee,
                expires_at: Some(until),
            } => json!({ "kind": "assigned", "assignee": assignee, "expires_at": until }),
        }
    }
}

/// A ticket's reasons in one fixed order: blockers (its own first), then
/// questions, then the holder; by id within each.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotReadyReasons(Vec<NotReady>);

impl NotReadyReasons {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The open blockers, inherited ones included.
    pub fn blockers(&self) -> Vec<&str> {
        self.0
            .iter()
            .filter_map(|reason| match reason {
                NotReady::Blocked { blocker, .. } => Some(blocker.as_str()),
                _ => None,
            })
            .collect()
    }

    /// The open blocking questions.
    pub fn questions(&self) -> Vec<&str> {
        self.0
            .iter()
            .filter_map(|reason| match reason {
                NotReady::Question { question } => Some(question.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn assignee(&self) -> Option<&str> {
        self.0.iter().find_map(|reason| match reason {
            NotReady::Assigned { assignee, .. } => Some(assignee.as_str()),
            _ => None,
        })
    }

    /// `assigned to X`, `assigned to X (lease until <stamp>)`.
    pub fn assigned_phrase(&self) -> Option<String> {
        self.0.iter().find_map(|reason| match reason {
            NotReady::Assigned {
                assignee,
                expires_at,
            } => Some(match expires_at {
                Some(until) => format!("assigned to {assignee} (lease until {until})"),
                None => format!("assigned to {assignee}"),
            }),
            _ => None,
        })
    }

    /// The blocked reasons alone (the `blockers` of the advice).
    pub fn blocked_json(&self) -> Value {
        self.0
            .iter()
            .filter(|reason| matches!(reason, NotReady::Blocked { .. }))
            .map(NotReady::json)
            .collect()
    }

    /// `A, B (via P)`: the open blockers, empty when not blocked.
    pub fn blocker_list(&self) -> String {
        let blockers: Vec<String> = self
            .0
            .iter()
            .filter_map(|reason| match reason {
                NotReady::Blocked {
                    blocker,
                    via: Some(via),
                } => Some(format!("{blocker} (via {via})")),
                NotReady::Blocked { blocker, via: None } => Some(blocker.clone()),
                _ => None,
            })
            .collect();
        blockers.join(", ")
    }

    /// `blocked by A, B (via P)`, when blocked.
    pub fn blocked_phrase(&self) -> Option<String> {
        let blockers = self.blocker_list();
        (!blockers.is_empty()).then(|| format!("blocked by {blockers}"))
    }

    /// `waiting on blocking question q-…`, when one is open.
    pub fn question_phrase(&self) -> Option<String> {
        let questions = self.questions();
        (!questions.is_empty()).then(|| {
            format!(
                "waiting on blocking question{} {}",
                if questions.len() == 1 { "" } else { "s" },
                questions.join(", ")
            )
        })
    }

    pub fn json(&self) -> Value {
        self.0.iter().map(NotReady::json).collect()
    }

    /// [`NotReadyReasons::json`] for a page that names things (TCK-p3gf): a
    /// blocker's `title`, a question's `text` and `clarify` (it was handed
    /// back to the agent).
    pub fn labelled_json(&self, labels: &ReasonLabels) -> Value {
        self.0
            .iter()
            .map(|reason| {
                let mut value = reason.json();
                match reason {
                    NotReady::Blocked { blocker, .. } => {
                        value["title"] = json!(labels.0.get(blocker).map(|(title, _)| title));
                    }
                    NotReady::Question { question } => {
                        let label = labels.0.get(question);
                        value["text"] = json!(label.map(|(text, _)| text));
                        value["clarify"] = json!(label.is_some_and(|(_, clarify)| *clarify));
                    }
                    NotReady::Assigned { .. } => {}
                }
                value
            })
            .collect()
    }
}

/// What the reasons of a project name, by id: a blocker's title, a blocking
/// question's text and whether it was handed back.
#[derive(Debug, Default)]
pub struct ReasonLabels(HashMap<String, (String, bool)>);

/// Every reason, `; `-joined: the wording `next` and `ready` share.
impl fmt::Display for NotReadyReasons {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let phrases: Vec<String> = [
            self.blocked_phrase(),
            self.question_phrase(),
            self.assigned_phrase(),
        ]
        .into_iter()
        .flatten()
        .collect();
        f.write_str(&phrases.join("; "))
    }
}

impl Store {
    /// Why each open, live ticket is not ready; a ready ticket is absent.
    pub fn not_ready(&self) -> Result<HashMap<String, NotReadyReasons>, TicketError> {
        reasons(&self.conn, None)
    }

    /// [`Store::not_ready`] at `now` without the details: the ticket, and
    /// whether a blocker is among its reasons.
    pub fn not_ready_kinds(&self, now: &str) -> Result<HashMap<String, bool>, TicketError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT ticket, MAX(kind = 'blocked') FROM ({NOT_READY_SQL}) GROUP BY ticket"
        ))?;
        let rows = stmt.query_map(named_params! {":now": now}, |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// [`Store::not_ready`] for one ticket (no reasons when it is ready,
    /// closed, deleted or unknown).
    pub fn not_ready_for(&self, id: &str) -> Result<NotReadyReasons, TicketError> {
        not_ready_tx(&self.conn, id)
    }

    /// The names behind every reason [`Store::not_ready`] can give.
    pub fn reason_labels(&self) -> Result<ReasonLabels, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title AS label, 0 AS clarify FROM tickets \
              WHERE id IN (SELECT blocker FROM blocks) \
             UNION ALL \
             SELECT id, question, clarify_at IS NOT NULL FROM questions \
              WHERE status = 'open' AND blocking = 1",
        )?;
        let labels = stmt
            .query_map([], |row| {
                Ok((
                    row.get("id")?,
                    (row.get("label")?, row.get::<_, bool>("clarify")?),
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ReasonLabels(labels))
    }
}

/// [`Store::not_ready`] for one ticket, inside the caller's transaction.
pub(super) fn not_ready_tx(conn: &Connection, id: &str) -> Result<NotReadyReasons, TicketError> {
    Ok(reasons(conn, Some(id))?.remove(id).unwrap_or_default())
}

fn reasons(
    conn: &Connection,
    id: Option<&str>,
) -> Result<HashMap<String, NotReadyReasons>, TicketError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT ticket, kind, ref, via FROM ({NOT_READY_SQL}) \
         WHERE :id IS NULL OR ticket = :id \
         ORDER BY ticket, CASE kind WHEN 'blocked' THEN 0 WHEN 'question' THEN 1 ELSE 2 END, \
         via IS NOT NULL, ref, via"
    ))?;
    let mut rows = stmt.query(named_params! { ":id": id, ":now": now_utc() })?;
    let mut all: HashMap<String, NotReadyReasons> = HashMap::new();
    while let Some(row) = rows.next()? {
        let ticket: String = row.get("ticket")?;
        let kind: String = row.get("kind")?;
        let value: String = row.get("ref")?;
        let entry = all.entry(ticket).or_default();
        match kind.as_str() {
            // A blocker counts once: direct before inherited.
            "blocked" if entry.blockers().contains(&value.as_str()) => {}
            "blocked" => entry.0.push(NotReady::Blocked {
                blocker: value,
                via: row.get("via")?,
            }),
            "question" => entry.0.push(NotReady::Question { question: value }),
            _ => entry.0.push(NotReady::Assigned {
                assignee: value,
                expires_at: row.get("via")?,
            }),
        }
    }
    Ok(all)
}
