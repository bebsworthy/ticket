//! Reason notes on status changes (TCK-s19b, SPEC §4.1) — pure: the text
//! rule, the target a `status.note` event names, and the join of the notes
//! to a ticket's status history. `store/status_notes.rs` reads and appends
//! the events; nothing else is stored.
//!
//! **The join is made on read.** A note names the entry it was written for
//! (`<status>@<time>`), and the fold of `history.log` may drop that entry: a
//! ticket closed on two clones keeps the earlier close (SPEC §5.2.1 steps 5
//! and 6). The note is then shown on the entry that was kept.

use serde::Serialize;

use crate::discussion::{Event, Op};
use crate::error::{ErrorKind, TicketError};
use crate::eventlog;
use crate::model::{StatusEntry, Ticket, TicketStatus};

/// The longest reason a command accepts, in characters.
pub const MAX_REASON_CHARS: usize = 500;

/// One note. `status` and `since` name the history entry it is shown on (its
/// own target when no entry has it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusNote {
    pub status: String,
    pub since: String,
    pub text: String,
    /// When the note was written.
    pub at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// The log's rule: one line of text, trimmed, not empty, no control
/// characters.
pub(crate) fn is_note_text(text: &str) -> bool {
    !text.is_empty()
        && text.trim() == text
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

/// A reason as a command or the API gets it: trimmed and checked.
pub fn reason(raw: &str) -> Result<String, TicketError> {
    let text = raw.trim();
    let invalid = |message: String| Err(TicketError::new(ErrorKind::Invalid, message));
    if text.is_empty() {
        return invalid("the reason is empty — leave it out, or say why".to_string());
    }
    if !is_note_text(text) {
        return invalid(
            "a reason is one line of plain text (no line breaks or control characters)".to_string(),
        );
    }
    let count = text.chars().count();
    if count > MAX_REASON_CHARS {
        return invalid(format!(
            "the reason is {count} characters long — at most {MAX_REASON_CHARS}"
        ));
    }
    Ok(text.to_string())
}

/// The `id` of a note on `status` entered at `at`: the entry's token
/// without its actor.
pub(crate) fn target(status: &str, at: &str) -> String {
    StatusEntry::new(status, at).token()
}

/// [`target`] read back: the status and the time.
pub(crate) fn parse_target(id: &str) -> Option<(&str, &str)> {
    let (status, at) = id.split_once('@')?;
    (TicketStatus::parse(status).is_some() && eventlog::is_canonical_time(at))
        .then_some((status, at))
}

/// A ticket's status entries: the recorded history, or for a ticket without
/// one (pre-TCK-0118) the current status.
pub fn entries(ticket: &Ticket) -> Vec<StatusEntry> {
    if ticket.status_history.is_empty() {
        vec![StatusEntry::new(&ticket.status, &ticket.status_changed_at)]
    } else {
        ticket.status_history.clone()
    }
}

/// The notes among `events` (in `(at, n, eid)` order), each on its entry.
pub(crate) fn join(events: &[Event], entries: &[StatusEntry]) -> Vec<StatusNote> {
    events
        .iter()
        .filter_map(|event| {
            let Op::StatusNote { text } = &event.op else {
                return None;
            };
            let (status, at) = parse_target(&event.id)?;
            let since = entry_of(entries, status, at).map_or(at, |entry| entry.at.as_str());
            Some(StatusNote {
                status: status.to_string(),
                since: since.to_string(),
                text: text.clone(),
                at: event.at.clone(),
                by: event.by.clone(),
            })
        })
        .collect()
}

/// The entry a note on `status` entered at `at` is shown on: that entry, or
/// the entry of the same status that was running then (the one the fold
/// kept).
fn entry_of<'a>(entries: &'a [StatusEntry], status: &str, at: &str) -> Option<&'a StatusEntry> {
    entries
        .iter()
        .find(|entry| entry.status == status && entry.at == at)
        .or_else(|| {
            entries
                .iter()
                .rfind(|entry| entry.at.as_str() <= at)
                .filter(|entry| entry.status == status)
        })
}

/// The notes on the ticket's current status entry.
pub fn current<'a>(
    ticket: &'a Ticket,
    notes: &'a [StatusNote],
) -> impl Iterator<Item = &'a StatusNote> {
    notes
        .iter()
        .filter(|note| note.status == ticket.status && note.since == ticket.status_changed_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T1: &str = "2026-11-24T10:00:00Z";
    const T2: &str = "2026-11-24T11:00:00Z";
    const T3: &str = "2026-11-24T12:00:00Z";

    fn since(entries: &[(&str, &str)], status: &str, at: &str) -> String {
        let entries: Vec<StatusEntry> = entries
            .iter()
            .map(|(status, at)| StatusEntry::new(status, at))
            .collect();
        let note = Event::new(
            T3,
            0,
            &target(status, at),
            None,
            Op::StatusNote { text: "why".into() },
        );
        join(&[note], &entries)[0].since.clone()
    }

    #[test]
    fn a_note_is_shown_on_the_entry_it_names() {
        let history = [("todo", T1), ("doing", T2), ("todo", T3)];
        assert_eq!(since(&history, "doing", T2), T2);
        assert_eq!(since(&history, "todo", T1), T1);
        assert_eq!(since(&history, "todo", T3), T3);
        // Two entries of one second: the one with the status.
        assert_eq!(since(&[("doing", T2), ("done", T2)], "doing", T2), T2);
    }

    #[test]
    fn a_folded_entry_hands_its_note_to_the_kept_one() {
        // Two clones closed it; the fold keeps the earlier close.
        assert_eq!(since(&[("doing", T1), ("done", T2)], "done", T3), T2);
        // Another status was running then: the note keeps its own target.
        assert_eq!(since(&[("done", T1), ("doing", T2)], "done", T3), T3);
        // Nothing is that old (the history has not arrived).
        assert_eq!(since(&[("done", T3)], "done", T1), T1);
    }

    #[test]
    fn a_target_is_a_known_status_at_a_canonical_time() {
        assert_eq!(parse_target(&target("doing", T1)), Some(("doing", T1)));
        for bad in [
            "doing",
            "doing@",
            "nope@2026-11-24T10:00:00Z",
            "doing@2026-11-24T10:00:00+00:00",
            "doing@2026-11-24T10:00:00Z@Boyd",
            "c-7k2m9xq",
        ] {
            assert_eq!(parse_target(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_reason_is_one_short_line() {
        assert_eq!(reason("  why not \n").unwrap(), "why not");
        assert_eq!(
            reason(&"é".repeat(MAX_REASON_CHARS))
                .unwrap()
                .chars()
                .count(),
            500
        );
        for bad in ["", " \n", "a\nb", "a\tb", "a\u{1b}[31mb", "a\u{2028}b"] {
            let err = reason(bad).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Invalid, "{bad:?}");
        }
        let err = reason(&"x".repeat(MAX_REASON_CHARS + 1)).unwrap_err();
        assert_eq!(
            err.message,
            "the reason is 501 characters long — at most 500"
        );
    }
}
