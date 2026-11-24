//! The parent-ticket status rule's messages (TCK-0116, SPEC §4.4): parent
//! status stays MANUAL — these only warn or suggest, never block and never
//! move anything. Four messages:
//!
//! 1. `open_children` — the parent itself moved to a closed status while
//!    it has open children (a `warning:`);
//! 2. `close` — a child change left an open parent with no open children
//!    (a `note:` suggesting `done`, or `canceled` when every child was);
//! 3. `match` — a child change moved the suggestion to an open status that
//!    differs from an open parent's status (a `note:`);
//! 4. `reopen` — a child opened (reopened, created open, linked or
//!    restored while open) under a closed parent (a `warning:`).
//!
//! Child-side messages fire only when the parent's suggested status
//! CHANGED and no longer matches the parent's status; moving the parent
//! itself fires only message 1. Tombstoned parents never message. The
//! text rides the output's advisory channel (stderr verbatim in markdown
//! mode, appended to `data.warnings` in JSON mode — exit code untouched);
//! the structured twin is `data.parent_hint` (+ `data.parent_hints`).

use serde_json::{json, Value};

use crate::error::TicketError;
use crate::model::TicketStatus;
use crate::project::resolution::ResolvedProject;
use crate::store::{is_open_status, ParentFamily};

/// What happened to the child, as the message phrases it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildEvent {
    /// A status move (`move`, `update` with status, API PATCH).
    Moved,
    /// `task new --parent` / `POST /api/tasks {parent}`.
    Created,
    /// A `parent` link added, removed or replaced — resolved per parent
    /// into linked/unlinked by membership.
    Link,
    /// Soft delete or purge.
    Deleted,
    /// Restore from the tombstone.
    Restored,
}

/// The four message kinds (`data.parent_hint.kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintKind {
    Close,
    Match,
    Reopen,
    OpenChildren,
}

impl HintKind {
    /// The wire spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            HintKind::Close => "close",
            HintKind::Match => "match",
            HintKind::Reopen => "reopen",
            HintKind::OpenChildren => "open_children",
        }
    }
}

/// One fired message: the text plus its structured twin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentHint {
    pub parent: String,
    pub parent_status: String,
    pub suggested_status: String,
    pub kind: HintKind,
    pub open_children: Vec<String>,
    /// The exact text (multi-line for `open_children`), `warning:` /
    /// `note:` prefix included.
    pub message: String,
}

impl ParentHint {
    /// `data.parent_hint` (SPEC §7).
    pub fn json(&self) -> Value {
        json!({
            "parent": self.parent,
            "parent_status": self.parent_status,
            "suggested_status": self.suggested_status,
            "kind": self.kind.as_str(),
            "open_children": self.open_children,
        })
    }
}

/// The before-state of the parents a child-side change can affect.
pub(crate) type Snapshot = Vec<(String, Option<ParentFamily>)>;

/// Snapshot the families of `parents` (deduplicated, order kept).
pub(crate) fn snapshot(
    resolved: &ResolvedProject,
    parents: &[Option<String>],
) -> Result<Snapshot, TicketError> {
    let mut out: Snapshot = Vec::new();
    for parent in parents.iter().flatten() {
        if out.iter().any(|(id, _)| id == parent) {
            continue;
        }
        out.push((parent.clone(), resolved.store.parent_family(parent)?));
    }
    Ok(out)
}

/// The child's current parent (for the pre-change snapshot).
pub(crate) fn parent_of(
    resolved: &ResolvedProject,
    child: &str,
) -> Result<Option<String>, TicketError> {
    resolved.store.parent_of(child)
}

/// After a child-side change: re-read each snapshotted parent (and the
/// child's current parent, should it be new) and evaluate the rule.
pub(crate) fn child_hints(
    resolved: &ResolvedProject,
    child: &str,
    event: ChildEvent,
    before: &Snapshot,
) -> Result<Vec<ParentHint>, TicketError> {
    let child_status = resolved
        .store
        .get_ticket(child)?
        .map(|ticket| ticket.status);
    let mut hints = Vec::new();
    for (parent, prior) in before {
        let Some(after) = resolved.store.parent_family(parent)? else {
            continue;
        };
        if let Some(hint) = evaluate(
            child,
            child_status.as_deref(),
            event,
            prior.as_ref(),
            &after,
        ) {
            hints.push(hint);
        }
    }
    Ok(hints)
}

/// Message 1: `parent` moved from `old_status` to a closed status while it
/// has open live children.
pub(crate) fn parent_close_hint(
    resolved: &ResolvedProject,
    parent: &str,
    old_status: &str,
    new_status: &str,
) -> Result<Option<ParentHint>, TicketError> {
    if old_status == new_status || is_open_status(new_status) {
        return Ok(None);
    }
    let Some(family) = resolved.store.parent_family(parent)? else {
        return Ok(None);
    };
    let open = family.open_children();
    let (Some(first), Some(suggested)) = (open.first(), family.suggestion()) else {
        return Ok(None);
    };
    let pad = " ".repeat(40);
    let message = format!(
        "warning: {parent} closed with {} open {}: {}.\n  \
         {:<40}ticket task {parent} move {suggested}\n  \
         {:<40}ticket task {first} link remove parent {parent}\n  \
         {pad}ticket task {first} link add related {parent}",
        open.len(),
        if open.len() == 1 { "child" } else { "children" },
        open.join(", "),
        "Reopen it if the feature is incomplete:",
        "Or make a child a plain relation:",
    );
    Ok(Some(ParentHint {
        parent: parent.to_string(),
        parent_status: new_status.to_string(),
        suggested_status: suggested.to_string(),
        kind: HintKind::OpenChildren,
        open_children: open,
        message,
    }))
}

/// The child-side rule (pure — unit-tested below). `before` is `None`
/// when the parent row did not exist (never for real callers) — read as
/// "no suggestion".
pub fn evaluate(
    child: &str,
    child_status: Option<&str>,
    event: ChildEvent,
    before: Option<&ParentFamily>,
    after: &ParentFamily,
) -> Option<ParentHint> {
    if !after.parent_live {
        return None;
    }
    let prior = before.and_then(ParentFamily::suggestion);
    let suggested = after.suggestion()?;
    if prior == Some(suggested) {
        return None; // the suggestion did not move
    }
    let parent = after.parent.as_str();
    let parent_status = after.parent_status.as_str();
    let member = after.children.iter().any(|(id, _)| id == child);
    let event = match event {
        ChildEvent::Link if member => Phrase::Linked,
        ChildEvent::Link => Phrase::Unlinked,
        ChildEvent::Moved => Phrase::Moved,
        ChildEvent::Created => Phrase::Created,
        ChildEvent::Deleted => Phrase::Deleted,
        ChildEvent::Restored => Phrase::Restored,
    };
    let status = child_status.unwrap_or("");
    let open = after.open_children();
    let hint = |kind: HintKind, message: String| ParentHint {
        parent: parent.to_string(),
        parent_status: parent_status.to_string(),
        suggested_status: suggested.to_string(),
        kind,
        open_children: open.clone(),
        message,
    };
    if is_open_status(parent_status) {
        if !is_open_status(suggested) {
            // Message 2 — the suggestion moved to (or between) the closed
            // statuses while the parent is still open: suggest the close.
            let closed = after.closed_count();
            let total = after.children.len();
            let subject = match event {
                Phrase::Moved => format!("{child} closed"),
                Phrase::Created => format!("{child} created as {status}"),
                Phrase::Linked => format!("{child} linked as a {status} child"),
                Phrase::Unlinked => format!("{child} unlinked"),
                Phrase::Deleted => format!("{child} deleted"),
                Phrase::Restored => format!("{child} restored"),
            };
            return Some(hint(
                HintKind::Close,
                format!(
                    "note: {subject} — {parent} has no open children left ({closed}/{total} \
                     closed). Close it if the feature is complete: ticket task {parent} move \
                     {suggested}"
                ),
            ));
        }
        if suggested == parent_status {
            return None;
        }
        // Message 3.
        let subject = match event {
            Phrase::Moved => format!("{child} moved to {status}"),
            Phrase::Created => format!("{child} created as {status}"),
            Phrase::Linked => format!("{child} linked as a {status} child"),
            Phrase::Unlinked => format!("{child} unlinked"),
            Phrase::Deleted => format!("{child} deleted"),
            Phrase::Restored => format!("{child} restored as {status}"),
        };
        let whose = if event == Phrase::Unlinked {
            "its former parent"
        } else {
            "its parent"
        };
        // When the child's own status is not the suggestion (it closed, or
        // left), say what drives the suggestion now.
        let driver = if status == suggested && !matches!(event, Phrase::Unlinked | Phrase::Deleted)
        {
            String::new()
        } else {
            format!(", and its most advanced open child is now {suggested}")
        };
        return Some(hint(
            HintKind::Match,
            format!(
                "note: {subject} — {whose} {parent} is in {parent_status}{driver}. Move it to \
                 match: ticket task {parent} move {suggested}"
            ),
        ));
    }
    if TicketStatus::parse(parent_status).is_some_and(TicketStatus::is_closed) {
        // Message 4 — only when THIS child opened under the closed parent.
        let opened =
            after.has_open_child(child) && !before.is_some_and(|b| b.has_open_child(child));
        if opened && is_open_status(suggested) {
            return Some(hint(
                HintKind::Reopen,
                format!(
                    "warning: {child} is open but its parent {parent} is {parent_status}. \
                     Reopen it: ticket task {parent} move {suggested}"
                ),
            ));
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phrase {
    Moved,
    Created,
    Linked,
    Unlinked,
    Deleted,
    Restored,
}

/// End each warning about the ticket's own status change with the command
/// that gives a reason for it (TCK-s19b); the `note:` kinds are suggestions
/// about the parent, not something to go past.
pub(crate) fn offer_reason(hints: &mut [ParentHint], command: &str) {
    for hint in hints {
        let label = match hint.kind {
            HintKind::OpenChildren => format!("{:<40}", "Or say why:"),
            HintKind::Reopen => "Or say why: ".to_string(),
            HintKind::Close | HintKind::Match => continue,
        };
        hint.message.push_str(&format!("\n  {label}{command}"));
    }
}

/// Fold fired hints into an output: the texts on the advisory channel,
/// `parent_hint` = the first, `parent_hints` = all (SPEC §7).
pub(crate) fn attach(
    mut out: crate::envelope::Output,
    hints: Vec<ParentHint>,
) -> crate::envelope::Output {
    if hints.is_empty() {
        return out;
    }
    if let Value::Object(map) = &mut out.data {
        map.insert("parent_hint".into(), hints[0].json());
        map.insert(
            "parent_hints".into(),
            Value::Array(hints.iter().map(ParentHint::json).collect()),
        );
    }
    out.advisories
        .extend(hints.into_iter().map(|hint| hint.message));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn family(parent_status: &str, children: &[(&str, &str)]) -> ParentFamily {
        ParentFamily {
            parent: "P-0001".into(),
            parent_status: parent_status.into(),
            parent_live: true,
            children: children
                .iter()
                .map(|(id, status)| (id.to_string(), status.to_string()))
                .collect(),
        }
    }

    #[test]
    fn worked_example_from_the_contract() {
        // Parent in backlog; child 1 → doing suggests doing.
        let before = family("backlog", &[("C-1", "backlog"), ("C-2", "backlog")]);
        let after = family("backlog", &[("C-1", "doing"), ("C-2", "backlog")]);
        let hint = evaluate(
            "C-1",
            Some("doing"),
            ChildEvent::Moved,
            Some(&before),
            &after,
        )
        .expect("match fires");
        assert_eq!(hint.kind, HintKind::Match);
        assert_eq!(
            hint.message,
            "note: C-1 moved to doing — its parent P-0001 is in backlog. Move it to match: \
             ticket task P-0001 move doing"
        );
        // Parent now doing; child 1 done, child 2 still backlog → backlog.
        let before = family("doing", &[("C-1", "doing"), ("C-2", "backlog")]);
        let after = family("doing", &[("C-1", "done"), ("C-2", "backlog")]);
        let hint = evaluate(
            "C-1",
            Some("done"),
            ChildEvent::Moved,
            Some(&before),
            &after,
        )
        .expect("the parent goes back down");
        assert_eq!(hint.suggested_status, "backlog");
        assert!(hint
            .message
            .contains("its most advanced open child is now backlog"));
        // A move that does not change the suggestion is silent.
        let before = family("doing", &[("C-1", "doing"), ("C-2", "todo")]);
        let after = family("doing", &[("C-1", "doing"), ("C-2", "backlog")]);
        assert_eq!(
            evaluate(
                "C-2",
                Some("backlog"),
                ChildEvent::Moved,
                Some(&before),
                &after
            ),
            None
        );
    }

    #[test]
    fn last_open_child_closing_suggests_done_or_canceled() {
        let before = family("doing", &[("C-1", "done"), ("C-2", "doing")]);
        let after = family("doing", &[("C-1", "done"), ("C-2", "done")]);
        let hint = evaluate(
            "C-2",
            Some("done"),
            ChildEvent::Moved,
            Some(&before),
            &after,
        )
        .expect("close fires");
        assert_eq!(hint.kind, HintKind::Close);
        assert_eq!(
            hint.message,
            "note: C-2 closed — P-0001 has no open children left (2/2 closed). Close it if \
             the feature is complete: ticket task P-0001 move done"
        );
        let after = family("doing", &[("C-1", "canceled"), ("C-2", "canceled")]);
        let before = family("doing", &[("C-1", "canceled"), ("C-2", "todo")]);
        let hint = evaluate(
            "C-2",
            Some("canceled"),
            ChildEvent::Moved,
            Some(&before),
            &after,
        )
        .expect("close fires");
        assert_eq!(hint.suggested_status, "canceled");
        // Already no open children: a canceled → done shift still re-suggests
        // the close (the suggestion changed and mismatches the open parent).
        let before = family("doing", &[("C-1", "canceled")]);
        let after = family("doing", &[("C-1", "canceled"), ("C-2", "done")]);
        let hint = evaluate("C-2", Some("done"), ChildEvent::Link, Some(&before), &after)
            .expect("close re-fires with the new suggestion");
        assert_eq!(hint.suggested_status, "done");
        assert!(hint
            .message
            .starts_with("note: C-2 linked as a done child — P-0001 has"));
        // A closed parent never gets message 2 (only message 4 on an opening).
        let before = family("done", &[("C-1", "canceled")]);
        let after = family("done", &[("C-1", "canceled"), ("C-2", "done")]);
        assert_eq!(
            evaluate("C-2", Some("done"), ChildEvent::Link, Some(&before), &after),
            None
        );
    }

    #[test]
    fn child_opening_under_a_closed_parent_warns() {
        let before = family("done", &[("C-1", "done")]);
        let after = family("done", &[("C-1", "todo")]);
        let hint = evaluate(
            "C-1",
            Some("todo"),
            ChildEvent::Moved,
            Some(&before),
            &after,
        )
        .expect("reopen fires");
        assert_eq!(hint.kind, HintKind::Reopen);
        assert_eq!(
            hint.message,
            "warning: C-1 is open but its parent P-0001 is done. Reopen it: ticket task P-0001 \
             move todo"
        );
        // An already-open child moving under a closed parent is quiet.
        let before = family("done", &[("C-1", "todo")]);
        let after = family("done", &[("C-1", "doing")]);
        assert_eq!(
            evaluate(
                "C-1",
                Some("doing"),
                ChildEvent::Moved,
                Some(&before),
                &after
            ),
            None
        );
    }

    #[test]
    fn tombstoned_parents_and_unknown_statuses_never_count() {
        let mut after = family("backlog", &[("C-1", "doing")]);
        after.parent_live = false;
        assert_eq!(
            evaluate("C-1", Some("doing"), ChildEvent::Moved, None, &after),
            None
        );
        assert_eq!(suggested_status(["weird"].into_iter()), None);
        assert_eq!(
            crate::store::suggested_status(["weird", "todo", "idea"].into_iter()),
            Some("todo")
        );
    }

    use crate::store::suggested_status;
}
