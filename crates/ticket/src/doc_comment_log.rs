//! The log of the comments on project documents (TCK-2gjd, SPEC §4.8) —
//! pure: the `_docs/comments.jsonl` ops and the fold, over the shared
//! [`crate::eventlog`] core. [`crate::doc_comments`] reads and writes the
//! file.
//!
//! One log for the project, and the only store: nothing of it is in the
//! database.
//!
//! **The fold** ([`fold`]) is a pure function of the event SET, so a union
//! of two logs folds the same whatever its line order:
//!
//! - `comment.add` creates the comment. Two different adds of one id are a
//!   conflict of the log;
//! - `comment.edit`, `comment.close` and `comment.reopen`: the last one
//!   counts. A close carries an optional note, which a reopen drops;
//! - `comment.remove` is terminal;
//! - an event on a comment whose add has not arrived waits for it.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::comments::Anchor;
use crate::discussion::is_hash_id;
use crate::docs::plain_relative;
use crate::eventlog::{self, json_string, optional_string_field, sort_dedupe, string_field, LogOp};
use crate::status_notes::is_note_text;

/// The event-format version this build writes (and reads).
pub const DOC_COMMENT_LOG_VERSION: u64 = 1;

/// The log's file name inside `<task_dir>/_docs/`.
pub const DOC_COMMENT_LOG: &str = "comments.jsonl";

/// One event of the log.
pub type Event = eventlog::Event<Op>;

/// A parsed log.
pub type ParsedLog = eventlog::ParsedLog<Op>;

/// The operations and their payloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// `path` of the document, where the comment was put in it, and the
    /// text that was there.
    Add {
        path: String,
        from: Anchor,
        to: Anchor,
        src: String,
        text: String,
    },
    Edit {
        text: String,
    },
    Close {
        note: Option<String>,
    },
    Reopen,
    Remove,
}

impl LogOp for Op {
    const FILE: &'static str = DOC_COMMENT_LOG;
    const VERSION: u64 = DOC_COMMENT_LOG_VERSION;

    fn min_version(&self) -> u64 {
        DOC_COMMENT_LOG_VERSION
    }

    fn name(&self) -> &'static str {
        match self {
            Op::Add { .. } => "comment.add",
            Op::Edit { .. } => "comment.edit",
            Op::Close { .. } => "comment.close",
            Op::Reopen => "comment.reopen",
            Op::Remove => "comment.remove",
        }
    }

    fn payload(&self) -> String {
        match self {
            Op::Add {
                path,
                from,
                to,
                src,
                text,
            } => format!(
                ",\"path\":{},\"from\":\"{from}\",\"to\":\"{to}\",\"src\":{},\"text\":{}",
                json_string(path),
                json_string(src),
                json_string(text)
            ),
            Op::Edit { text } => format!(",\"text\":{}", json_string(text)),
            Op::Close { note: Some(note) } => format!(",\"note\":{}", json_string(note)),
            Op::Close { note: None } | Op::Reopen | Op::Remove => String::new(),
        }
    }

    fn parse(
        _version: u64,
        name: &str,
        map: &Map<String, Value>,
    ) -> Result<(Op, &'static [&'static str]), String> {
        Ok(match name {
            "comment.add" => {
                let path = string_field(map, "path")?;
                if !is_document_path(&path) {
                    return Err(format!(
                        "\"path\" {path:?} is not a path inside the project"
                    ));
                }
                let from = anchor_field(map, "from")?;
                let to = anchor_field(map, "to")?;
                if from > to {
                    return Err(format!("\"to\" {to} is before \"from\" {from}"));
                }
                (
                    Op::Add {
                        path,
                        from,
                        to,
                        src: string_field(map, "src")?,
                        text: string_field(map, "text")?,
                    },
                    &["path", "from", "to", "src", "text"],
                )
            }
            "comment.edit" => (
                Op::Edit {
                    text: string_field(map, "text")?,
                },
                &["text"],
            ),
            "comment.close" => {
                let note = optional_string_field(map, "note")?;
                if note.as_deref().is_some_and(|note| !is_note_text(note)) {
                    return Err("\"note\" is not one line of plain text".to_string());
                }
                (Op::Close { note }, &["note"])
            }
            "comment.reopen" => (Op::Reopen, &[]),
            "comment.remove" => (Op::Remove, &[]),
            other => return Err(eventlog::unknown_op(other)),
        })
    }

    fn check_id(&self, id: &str) -> Result<(), String> {
        if id.starts_with("c-") && is_hash_id(id) {
            Ok(())
        } else {
            Err(format!("\"id\" {id:?} is not a comment id"))
        }
    }
}

/// A path a comment can be on: relative to the project root, plain, and one
/// line. Whether the file may be read is for [`crate::docs::read`] to say.
pub fn is_document_path(path: &str) -> bool {
    plain_relative(path) && !path.chars().any(char::is_control)
}

fn anchor_field(map: &Map<String, Value>, key: &str) -> Result<Anchor, String> {
    let raw = string_field(map, key)?;
    Anchor::parse(&raw)
        .ok()
        .filter(|anchor| anchor.line >= 1 && anchor.char >= 1)
        .ok_or_else(|| format!("\"{key}\" {raw:?} is not a position (L3-C1)"))
}

/// Parse a whole log. Errors name the 1-based line.
pub fn parse_log(bytes: &[u8]) -> Result<ParsedLog, String> {
    eventlog::parse_log(bytes)
}

// --- fold -----------------------------------------------------------------------------

/// One comment as the fold sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocComment {
    pub id: String,
    pub path: String,
    /// Where it was put, in the document as it was then.
    pub from: Anchor,
    pub to: Anchor,
    /// The text between them, then.
    pub src: String,
    pub text: String,
    /// When it was written, or last edited.
    pub date: String,
    pub created_at: String,
    pub created_n: i64,
    /// Who wrote it.
    pub actor: Option<String>,
    /// `None` = open.
    pub closed: Option<Closed>,
    pub deleted_at: Option<String>,
}

/// The close of a comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closed {
    pub at: String,
    pub by: Option<String>,
    pub note: Option<String>,
}

impl DocComment {
    /// Neither closed nor removed.
    pub fn is_open(&self) -> bool {
        self.closed.is_none() && self.deleted_at.is_none()
    }
}

/// Fold the events of a log: its comments, oldest first.
pub fn fold(events: &[Event]) -> Result<Vec<DocComment>, String> {
    let mut comments: Vec<DocComment> = Vec::new();
    let mut known: HashMap<String, (usize, String)> = HashMap::new();
    for event in sort_dedupe(events.iter().cloned()) {
        if let Op::Add {
            path,
            from,
            to,
            src,
            text,
        } = event.op
        {
            if let Some((_, first)) = known.get(&event.id) {
                return Err(format!(
                    "id collision: {} is added by two different events ({first} and {})",
                    event.id, event.eid
                ));
            }
            known.insert(event.id.clone(), (comments.len(), event.eid));
            comments.push(DocComment {
                id: event.id,
                path,
                from,
                to,
                src,
                text,
                date: event.at.clone(),
                created_at: event.at,
                created_n: event.n,
                actor: event.by,
                closed: None,
                deleted_at: None,
            });
            continue;
        }
        // An event on an unknown comment waits for its add (a later pull).
        let Some(comment) = known
            .get(&event.id)
            .and_then(|(index, _)| comments.get_mut(*index))
            .filter(|comment| comment.deleted_at.is_none())
        else {
            continue;
        };
        match event.op {
            Op::Add { .. } => {}
            Op::Edit { text } => {
                comment.text = text;
                comment.date = event.at;
            }
            Op::Close { note } => {
                comment.closed = Some(Closed {
                    at: event.at,
                    by: event.by,
                    note,
                });
            }
            Op::Reopen => comment.closed = None,
            Op::Remove => comment.deleted_at = Some(event.at),
        }
    }
    Ok(comments)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eventlog::{parse_line, render_log};

    const ID: &str = "c-7k2m9xq";

    fn at(line: usize, char: usize) -> Anchor {
        Anchor { line, char }
    }

    fn add(path: &str) -> Op {
        Op::Add {
            path: path.to_string(),
            from: at(3, 1),
            to: at(3, 6),
            src: "a \"b\"\n".to_string(),
            text: "Why?".to_string(),
        }
    }

    fn event(second: u32, op: Op) -> Event {
        let time = format!("2026-11-25T10:00:{second:02}Z");
        Event::new(&time, 0, ID, Some("ada".to_string()), op)
    }

    #[test]
    fn every_op_reads_back_as_written() {
        for op in [
            add("docs/a b.md"),
            Op::Edit {
                text: "x\ny".into(),
            },
            Op::Close { note: None },
            Op::Close {
                note: Some("done in é".into()),
            },
            Op::Reopen,
            Op::Remove,
        ] {
            let event = event(0, op);
            let line = event.line();
            assert_eq!(parse_line::<Op>(line.trim_end()).unwrap(), event, "{line}");
        }
    }

    /// The bytes are a contract: another clone's build must read them.
    #[test]
    fn the_line_of_an_add() {
        assert_eq!(
            event(0, add("docs/SPEC.md")).line(),
            "{\"v\":1,\"eid\":\"EID\",\"at\":\"2026-11-25T10:00:00Z\",\"n\":0,\
             \"op\":\"comment.add\",\"id\":\"c-7k2m9xq\",\"by\":\"ada\",\
             \"path\":\"docs/SPEC.md\",\"from\":\"L3-C1\",\"to\":\"L3-C6\",\
             \"src\":\"a \\\"b\\\"\\n\",\"text\":\"Why?\"}\n"
                .replace("EID", &event(0, add("docs/SPEC.md")).eid)
        );
    }

    #[test]
    fn a_malformed_line_is_refused() {
        let refused = |op: Op| {
            let event = event(0, op);
            parse_line::<Op>(event.line().trim_end()).unwrap_err()
        };
        for path in [
            "",
            "/etc/passwd",
            "../a.md",
            "a/../b.md",
            "./a.md",
            "a//b.md",
            "a\\b.md",
            "a\nb.md",
            "a\u{1b}.md",
        ] {
            let err = refused(add(path));
            assert!(err.contains("not a path inside"), "{path:?}: {err}");
        }
        let span = |from, to| Op::Add {
            path: "a.md".into(),
            from,
            to,
            src: "x".into(),
            text: "y".into(),
        };
        assert!(refused(span(at(0, 1), at(1, 1))).contains("not a position"));
        assert!(refused(span(at(2, 1), at(1, 9))).contains("is before"));
        for note in ["", " x", "a\nb"] {
            let err = refused(Op::Close {
                note: Some(note.into()),
            });
            assert!(err.contains("one line"), "{note:?}: {err}");
        }
        // Another log's ids, and a question's.
        for id in ["q-7k2m9xq", "a-7k2m9xq", "c-0000001", "c-7k2"] {
            let event = Event::new("2026-11-25T10:00:00Z", 0, id, None, Op::Reopen);
            let err = parse_line::<Op>(event.line().trim_end()).unwrap_err();
            assert!(err.contains("not a comment id"), "{id}: {err}");
        }
        let newer = event(0, Op::Reopen).line().replace("\"v\":1", "\"v\":2");
        let err = parse_line::<Op>(newer.trim_end()).unwrap_err();
        assert!(err.contains("written by a newer ticket"), "{err}");
        let op = event(0, Op::Reopen).line().replace("reopen", "reply");
        let err = parse_line::<Op>(op.trim_end()).unwrap_err();
        assert!(err.contains("unknown op"), "{err}");
    }

    #[test]
    fn the_fold_is_the_same_in_any_order() {
        let events = vec![
            event(0, add("a.md")),
            event(1, Op::Close { note: None }),
            event(2, Op::Reopen),
            event(3, Op::Edit { text: "New".into() }),
            event(
                4,
                Op::Close {
                    note: Some("fixed".into()),
                },
            ),
        ];
        let folded = fold(&events).unwrap();
        assert_eq!(folded.len(), 1);
        assert_eq!(folded[0].text, "New");
        assert_eq!(folded[0].date, "2026-11-25T10:00:03Z");
        assert_eq!(folded[0].created_at, "2026-11-25T10:00:00Z");
        assert_eq!(
            folded[0].closed,
            Some(Closed {
                at: "2026-11-25T10:00:04Z".into(),
                by: Some("ada".into()),
                note: Some("fixed".into()),
            })
        );
        // A union merge keeps both copies of a line, in any order.
        let mut shuffled: Vec<Event> = events.iter().rev().cloned().collect();
        shuffled.extend(events);
        let parsed = parse_log(render_log(&shuffled).as_bytes()).unwrap();
        assert_eq!(fold(&parsed.events).unwrap(), folded);
    }

    #[test]
    fn a_reopen_drops_the_note_and_a_remove_is_final() {
        let mut events = vec![
            event(0, add("a.md")),
            event(
                1,
                Op::Close {
                    note: Some("n".into()),
                },
            ),
            event(2, Op::Reopen),
        ];
        assert!(fold(&events).unwrap()[0].is_open());
        events.push(event(3, Op::Remove));
        events.push(event(4, Op::Reopen));
        events.push(event(5, Op::Edit { text: "x".into() }));
        let folded = fold(&events).unwrap();
        assert_eq!(
            folded[0].deleted_at.as_deref(),
            Some("2026-11-25T10:00:03Z")
        );
        assert_eq!(folded[0].text, "Why?");
        assert!(!folded[0].is_open());
    }

    #[test]
    fn an_event_waits_for_its_add_and_two_adds_collide() {
        let close = event(1, Op::Close { note: None });
        assert!(fold(std::slice::from_ref(&close)).unwrap().is_empty());
        let folded = fold(&[close, event(0, add("a.md"))]).unwrap();
        assert!(folded[0].closed.is_some());
        let err = fold(&[event(0, add("a.md")), event(0, add("b.md"))]).unwrap_err();
        assert!(err.contains("id collision: c-7k2m9xq"), "{err}");
    }
}
