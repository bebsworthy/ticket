//! The discussion event log (TCK-0131, SPEC §4.2/§4.3/§5.2.1) — pure: the
//! `discussion.jsonl` line codec, the content-addressed event id, the
//! strict parser, the fold, and the backfill synthesis. No I/O, no SQL:
//! `store/discussion.rs` persists, `mirror/discussion.rs` reads and writes
//! the file.
//!
//! The line format, the eid, the order and the parser's strictness are the
//! shared [`crate::eventlog`] core's; this module brings the ops and the fold.
//!
//! **The fold** ([`fold`]) is a pure function of the event SET: replaying it
//! twice, or over a union-merged file with duplicated or shuffled lines,
//! gives the same state. Local verbs keep their strict CLI errors; only the
//! fold is lenient (the concurrent-reversal and stale-resolve rules below).
//!
//! **Versions** (TCK-97av, TCK-s19b, TCK-5mw7, SPEC §5.2.1): this build reads
//! `1..=`[`LOG_VERSION`] and writes each new line at the lowest version that
//! can hold its op ([`LogOp::min_version`]): 3 for `status.note` and for a
//! comment on the report (TCK-5mw7), else [`BASE_LOG_VERSION`] 2 (v1 and v2 share one key set and one op set). Each
//! event keeps the `v` it was written with — `v` is part of the eid
//! preimage, so an older line re-renders byte-identical with its original
//! eid. The backfill keeps writing v1 ([`BACKFILL_LOG_VERSION`]) so a re-run
//! on any clone reproduces the same lines.
//!
//! **Status notes** (TCK-s19b) ride the log but belong to the ticket's
//! status history, not to a comment or question: the fold skips them, and
//! [`crate::status_notes`] joins them to their entries on read.

use std::collections::HashMap;

use serde_json::{Map, Value};

pub use crate::eventlog::next_stamp;
use crate::eventlog::{self, collision, json_string, LogOp};
use crate::status_notes;

/// The highest event-format version this build knows; it reads
/// `1..=LOG_VERSION`.
pub const LOG_VERSION: u64 = 3;

/// The version every op is written at that needs no newer one.
pub const BASE_LOG_VERSION: u64 = 2;

/// The version that brought `status.note` (TCK-s19b).
const STATUS_NOTE_VERSION: u64 = 3;

/// The version that brought comments on the report (TCK-5mw7).
const REPORT_COMMENT_VERSION: u64 = 3;

/// The `target` of a comment on the report.
const REPORT: &str = "report";

/// The version the backfill stamps (TCK-97av): its lines must reproduce
/// what every earlier release synthesized, eids included.
pub const BACKFILL_LOG_VERSION: u64 = 1;

/// The per-ticket log's file name inside `<ID>-<slug>/`.
pub const DISCUSSION_LOG: &str = "discussion.jsonl";

/// The shortest random suffix a comment/question id carries (`c-7k2m9xq`).
pub const MIN_DISCUSSION_SUFFIX: usize = 7;

/// One event of the log. `by` is the writer's actor (TCK-0137; `None` when
/// unknown: every event before TCK-0137, the backfill) — the fold records
/// it on the entity (comment author, question asked/answered/resolved/
/// revised by).
pub type Event = eventlog::Event<Op>;

/// A parsed `discussion.jsonl`.
pub type ParsedLog = eventlog::ParsedLog<Op>;

/// The operations and their payloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    CommentAdd {
        target: String,
        /// The `target_revision` document hash at comment time.
        rev: String,
        from: String,
        to: String,
        src: String,
        text: String,
        /// The legacy id of a backfilled comment.
        was: Option<String>,
    },
    CommentEdit {
        text: String,
    },
    CommentClose,
    CommentReopen,
    CommentRemove,
    QuestionAdd {
        body: QuestionBody,
        was: Option<String>,
    },
    QuestionAnswer {
        text: String,
    },
    /// 1-based, the CLI spelling. TCK-6cbv: `replace` (written `true`,
    /// absent otherwise) clears every approval before setting this one —
    /// the single-choice approve; without it the approve adds (a
    /// `multiple` question, and every line written before TCK-6cbv).
    QuestionApprove {
        suggestion: i64,
        replace: bool,
    },
    /// `basis`: the eid of the last decision event the writer folded.
    QuestionResolve {
        basis: String,
    },
    QuestionReopen,
    /// TCK-sydn: replace the whole body of an open or answered question.
    QuestionEdit {
        body: QuestionBody,
    },
    /// TCK-6cbv: the human asks the agent for more context on an open
    /// question (`note` omitted when none). Not a decision.
    QuestionClarify {
        note: Option<String>,
    },
    /// TCK-6cbv: withdraw the clarify flag.
    QuestionUnclarify,
    /// TCK-6cbv: withdraw approval `suggestion` (1-based), or every
    /// approval when absent. A decision.
    QuestionUnapprove {
        suggestion: Option<i64>,
    },
    /// TCK-6cbv: clear the free answer. A decision.
    QuestionUnanswer,
    /// TCK-s19b: the reason of one status change. The event's `id` names
    /// the status entry (`<status>@<time>`).
    StatusNote {
        text: String,
    },
}

/// One option of a question (TCK-97av): the title (`text`, the frozen
/// name) and free markdown `detail`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptionBody {
    pub text: String,
    pub detail: Option<String>,
}

/// What a question asks (TCK-97av) — the `question.add` payload, shared by
/// `question.edit` (TCK-sydn: whole-body replace). `recommended` and
/// `default` are 1-based option indexes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestionBody {
    pub text: String,
    pub context: Option<String>,
    pub suggestions: Vec<OptionBody>,
    pub recommended: Option<i64>,
    pub default: Option<i64>,
    pub blocking: bool,
    pub multiple: bool,
}

impl QuestionBody {
    /// A body with only the question text and option titles (what every
    /// event before TCK-97av carries).
    pub fn plain(text: String, suggestions: Vec<String>) -> QuestionBody {
        QuestionBody {
            text,
            suggestions: suggestions
                .into_iter()
                .map(|text| OptionBody { text, detail: None })
                .collect(),
            ..QuestionBody::default()
        }
    }

    /// The structural rules the input parser and the event parser share:
    /// `recommended`/`default` name an option (1-based), `multiple` needs
    /// two options. The message is the input's `line N:` tail.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_keyed().map_err(|(_, message)| message)
    }

    /// [`QuestionBody::validate`] naming the offending key too
    /// (`"recommended"`, `"default"` or `"multiple"`) — the input
    /// front-ends map it to the physical line that set the key (TCK-vhsa).
    pub fn validate_keyed(&self) -> Result<(), (&'static str, String)> {
        let len = self.suggestions.len();
        for (key, index) in [("recommended", self.recommended), ("default", self.default)] {
            let Some(index) = index else { continue };
            if len == 0 {
                return Err((key, format!("{key} needs suggestions")));
            }
            if index < 1 || index as u64 > len as u64 {
                return Err((
                    key,
                    format!(
                        "{key} {index} is out of range — the question has {len} suggestion{}",
                        if len == 1 { "" } else { "s" }
                    ),
                ));
            }
        }
        if self.multiple && len < 2 {
            return Err((
                "multiple",
                format!("multiple needs at least 2 suggestions ({len} given)"),
            ));
        }
        Ok(())
    }
}

impl Op {
    /// The `op` key's value.
    pub fn name(&self) -> &'static str {
        match self {
            Op::CommentAdd { .. } => "comment.add",
            Op::CommentEdit { .. } => "comment.edit",
            Op::CommentClose => "comment.close",
            Op::CommentReopen => "comment.reopen",
            Op::CommentRemove => "comment.remove",
            Op::QuestionAdd { .. } => "question.add",
            Op::QuestionAnswer { .. } => "question.answer",
            Op::QuestionApprove { .. } => "question.approve",
            Op::QuestionResolve { .. } => "question.resolve",
            Op::QuestionReopen => "question.reopen",
            Op::QuestionEdit { .. } => "question.edit",
            Op::QuestionClarify { .. } => "question.clarify",
            Op::QuestionUnclarify => "question.unclarify",
            Op::QuestionUnapprove { .. } => "question.unapprove",
            Op::QuestionUnanswer => "question.unanswer",
            Op::StatusNote { .. } => "status.note",
        }
    }

    /// `true` for the comment ops (ids `c-…`).
    pub fn is_comment(&self) -> bool {
        self.name().starts_with("comment.")
    }
}

impl LogOp for Op {
    const FILE: &'static str = DISCUSSION_LOG;
    const VERSION: u64 = LOG_VERSION;

    fn min_version(&self) -> u64 {
        match self {
            Op::StatusNote { .. } => STATUS_NOTE_VERSION,
            Op::CommentAdd { target, .. } if target == REPORT => REPORT_COMMENT_VERSION,
            _ => BASE_LOG_VERSION,
        }
    }

    fn name(&self) -> &'static str {
        Op::name(self)
    }

    /// The payload, rendered as `,"key":value` pairs in the fixed order.
    fn payload(&self) -> String {
        let mut out = String::new();
        let mut push = |key: &str, value: String| {
            out.push(',');
            out.push_str(&json_string(key));
            out.push(':');
            out.push_str(&value);
        };
        match self {
            Op::CommentAdd {
                target,
                rev,
                from,
                to,
                src,
                text,
                was,
            } => {
                push("target", json_string(target));
                push("rev", json_string(rev));
                push("from", json_string(from));
                push("to", json_string(to));
                push("src", json_string(src));
                push("text", json_string(text));
                if let Some(was) = was {
                    push("was", json_string(was));
                }
            }
            Op::CommentEdit { text } | Op::QuestionAnswer { text } | Op::StatusNote { text } => {
                push("text", json_string(text))
            }
            Op::QuestionAdd { body, was } => {
                // TCK-97av: `text, context?, suggestions, recommended?,
                // default?, blocking?, multiple?, was?`; an option is a plain
                // string unless it has detail.
                push_body(&mut push, body);
                if let Some(was) = was {
                    push("was", json_string(was));
                }
            }
            // TCK-sydn: the add's body keys, in the add's order, no `was`.
            Op::QuestionEdit { body } => push_body(&mut push, body),
            Op::QuestionApprove {
                suggestion,
                replace,
            } => {
                push("suggestion", suggestion.to_string());
                // TCK-6cbv: `replace` after `suggestion`, only when true.
                if *replace {
                    push("replace", "true".to_string());
                }
            }
            Op::QuestionResolve { basis } => push("basis", json_string(basis)),
            Op::QuestionClarify { note } => {
                if let Some(note) = note {
                    push("note", json_string(note));
                }
            }
            Op::QuestionUnapprove { suggestion } => {
                if let Some(suggestion) = suggestion {
                    push("suggestion", suggestion.to_string());
                }
            }
            Op::CommentClose
            | Op::CommentReopen
            | Op::CommentRemove
            | Op::QuestionReopen
            | Op::QuestionUnclarify
            | Op::QuestionUnanswer => {}
        }
        out
    }

    fn parse(
        version: u64,
        name: &str,
        map: &Map<String, Value>,
    ) -> Result<(Op, &'static [&'static str]), String> {
        let mut allowed: &'static [&'static str] = &[];
        let op = match name {
            "comment.add" => {
                allowed = &["target", "rev", "from", "to", "src", "text", "was"];
                let target = eventlog::string_field(map, "target")?;
                if target == REPORT && version < REPORT_COMMENT_VERSION {
                    return Err(format!(
                        "a comment on the report needs event format v{REPORT_COMMENT_VERSION} \
                         (the line is v{version})"
                    ));
                }
                if !matches!(target.as_str(), "desc" | "spec" | REPORT) {
                    return Err(format!(
                        "\"target\" {target:?} must be desc, spec or report"
                    ));
                }
                let from = eventlog::string_field(map, "from")?;
                let to = eventlog::string_field(map, "to")?;
                for (key, anchor) in [("from", &from), ("to", &to)] {
                    if crate::comments::Anchor::parse(anchor).is_err() {
                        return Err(format!(
                            "\"{key}\" {anchor:?} is not an L<line>-C<char> anchor"
                        ));
                    }
                }
                Op::CommentAdd {
                    target,
                    rev: eventlog::string_field(map, "rev")?,
                    from,
                    to,
                    src: eventlog::string_field(map, "src")?,
                    text: eventlog::string_field(map, "text")?,
                    was: eventlog::optional_string_field(map, "was")?,
                }
            }
            "comment.edit" => {
                allowed = &["text"];
                Op::CommentEdit {
                    text: eventlog::string_field(map, "text")?,
                }
            }
            "comment.close" => Op::CommentClose,
            "comment.reopen" => Op::CommentReopen,
            "comment.remove" => Op::CommentRemove,
            "question.add" => {
                allowed = &[
                    "text",
                    "context",
                    "suggestions",
                    "recommended",
                    "default",
                    "blocking",
                    "multiple",
                    "was",
                ];
                Op::QuestionAdd {
                    body: parse_question_body(map)?,
                    was: eventlog::optional_string_field(map, "was")?,
                }
            }
            "question.answer" => {
                allowed = &["text"];
                Op::QuestionAnswer {
                    text: eventlog::string_field(map, "text")?,
                }
            }
            "question.approve" => {
                allowed = &["suggestion", "replace"];
                let suggestion = match suggestion_number(map)? {
                    Some(suggestion) => suggestion,
                    None => return Err("missing \"suggestion\"".to_string()),
                };
                // TCK-6cbv: one spelling — `true` when present.
                let replace = match map.get("replace") {
                    None => false,
                    Some(serde_json::Value::Bool(true)) => true,
                    Some(_) => return Err("\"replace\" must be true when present".to_string()),
                };
                Op::QuestionApprove {
                    suggestion,
                    replace,
                }
            }
            "question.resolve" => {
                allowed = &["basis"];
                Op::QuestionResolve {
                    basis: eventlog::string_field(map, "basis")?,
                }
            }
            "question.reopen" => Op::QuestionReopen,
            "question.edit" => {
                allowed = &[
                    "text",
                    "context",
                    "suggestions",
                    "recommended",
                    "default",
                    "blocking",
                    "multiple",
                ];
                Op::QuestionEdit {
                    body: parse_question_body(map)?,
                }
            }
            "question.clarify" => {
                allowed = &["note"];
                // TCK-6cbv: a note is non-empty text (none = the key omitted).
                let note = match map.get("note") {
                    None => None,
                    Some(serde_json::Value::String(note)) if !note.is_empty() => Some(note.clone()),
                    Some(serde_json::Value::String(_)) => {
                        return Err("\"note\" is empty (omit it instead)".to_string())
                    }
                    Some(_) => return Err("\"note\" is not a string".to_string()),
                };
                Op::QuestionClarify { note }
            }
            "question.unclarify" => Op::QuestionUnclarify,
            "question.unapprove" => {
                allowed = &["suggestion"];
                Op::QuestionUnapprove {
                    suggestion: suggestion_number(map)?,
                }
            }
            "question.unanswer" => Op::QuestionUnanswer,
            "status.note" => {
                if version < STATUS_NOTE_VERSION {
                    return Err(format!(
                        "op status.note needs event format v{STATUS_NOTE_VERSION} (the line is \
                         v{version})"
                    ));
                }
                allowed = &["text"];
                let text = eventlog::string_field(map, "text")?;
                if !status_notes::is_note_text(&text) {
                    return Err("\"text\" is not one line of text".to_string());
                }
                Op::StatusNote { text }
            }
            other => return Err(eventlog::unknown_op(other)),
        };
        Ok((op, allowed))
    }

    fn check_id(&self, id: &str) -> Result<(), String> {
        if matches!(self, Op::StatusNote { .. }) {
            return match status_notes::parse_target(id) {
                Some(_) => Ok(()),
                None => Err(format!(
                    "\"id\" {id:?} is not a status entry (doing@2026-08-24T18:00:00Z)"
                )),
            };
        }
        let shape_ok = (is_hash_id(id) || is_legacy_id(id))
            && id.starts_with(if self.is_comment() { "c-" } else { "q-" });
        if shape_ok {
            return Ok(());
        }
        Err(format!(
            "\"id\" {id:?} is not a {} id",
            if self.is_comment() {
                "comment"
            } else {
                "question"
            }
        ))
    }
}

/// The question body's payload keys (`question.add` and `question.edit`):
/// `text, context?, suggestions, recommended?, default?, blocking?,
/// multiple?`.
fn push_body(push: &mut impl FnMut(&str, String), body: &QuestionBody) {
    push("text", json_string(&body.text));
    if let Some(context) = &body.context {
        push("context", json_string(context));
    }
    let items: Vec<String> = body
        .suggestions
        .iter()
        .map(|option| match &option.detail {
            None => json_string(&option.text),
            Some(detail) => format!(
                "{{\"text\":{},\"detail\":{}}}",
                json_string(&option.text),
                json_string(detail)
            ),
        })
        .collect();
    push("suggestions", format!("[{}]", items.join(",")));
    if let Some(recommended) = body.recommended {
        push("recommended", recommended.to_string());
    }
    if let Some(default) = body.default {
        push("default", default.to_string());
    }
    if body.blocking {
        push("blocking", "true".to_string());
    }
    if body.multiple {
        push("multiple", "true".to_string());
    }
}

// --- ids ----------------------------------------------------------------------------

/// The suffix length of a fresh comment/question id for a project holding
/// `count` comments + questions (or assets): TCK-0128's birthday rule over
/// the whole alphabet, never below [`MIN_DISCUSSION_SUFFIX`].
pub fn id_len(count: u64) -> usize {
    crate::ids::suffix_len(count + 1, crate::ids::CROCKFORD).max(MIN_DISCUSSION_SUFFIX)
}

/// `c-` + 6+ digits / `q-` + 6+ digits: the pre-TCK-0131 sequential shape
/// that lives on only as an alias.
pub fn is_legacy_id(id: &str) -> bool {
    match id.split_once('-') {
        Some(("c" | "q", digits)) => {
            digits.len() >= 6 && digits.bytes().all(|b| b.is_ascii_digit())
        }
        _ => false,
    }
}

/// `c-`/`q-` + a hash suffix (lowercase Crockford, ≥ 7, with a letter).
pub fn is_hash_id(id: &str) -> bool {
    match id.split_once('-') {
        Some(("c" | "q", suffix)) => {
            suffix.len() >= MIN_DISCUSSION_SUFFIX && crate::ids::is_hash_suffix(suffix)
        }
        _ => false,
    }
}

/// The canonical spelling of a typed comment/question id (trimmed,
/// lowercase — issued ids are lowercase in both shapes).
pub fn canonical_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// The content-derived id of a backfilled row (TCK-0131 migration):
/// `<prefix>-` + base32(sha256(kind | ticket | legacy | date | text)),
/// `len` characters, extended one at a time while the prefix is all
/// digits or already `taken` — deterministic, so a re-run agrees and two
/// clones holding the same legacy number get different ids.
pub fn derive_id(
    prefix: &str,
    ticket: &str,
    legacy: &str,
    date: &str,
    text: &str,
    len: usize,
    taken: &dyn Fn(&str) -> bool,
) -> String {
    eventlog::derive_id(
        prefix,
        &format!("ticket-discussion-id-v1\0{prefix}\0{ticket}\0{legacy}\0{date}\0{text}"),
        len,
        taken,
    )
}

// --- parsing --------------------------------------------------------------------------

/// Parse a whole `discussion.jsonl`. Errors name the 1-based line.
pub fn parse_log(bytes: &[u8]) -> Result<ParsedLog, String> {
    eventlog::parse_log(bytes)
}

/// Parse and verify one line (no trailing newline).
pub fn parse_line(line: &str) -> Result<Event, String> {
    eventlog::parse_line(line)
}

/// Dedupe by eid and sort by `(at, n, eid)` — the fold order.
pub fn sort_dedupe(events: impl IntoIterator<Item = Event>) -> Vec<Event> {
    eventlog::sort_dedupe(events)
}

/// The 1-based `suggestion` key of `question.approve` / (TCK-6cbv)
/// `question.unapprove`; `None` when absent.
fn suggestion_number(
    map: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<i64>, String> {
    match map.get("suggestion") {
        None => Ok(None),
        Some(serde_json::Value::Number(number)) => number
            .as_i64()
            .filter(|n| *n >= 1)
            .map(Some)
            .ok_or_else(|| "\"suggestion\" is not a 1-based number".to_string()),
        Some(_) => Err("\"suggestion\" is not a 1-based number".to_string()),
    }
}

/// The TCK-97av question body of a `question.add` (and TCK-sydn
/// `question.edit`) line. Each new key has
/// exactly one spelling (an absent key is the default, so `false`, `null`
/// and an empty text are refused), and the ranges are
/// [`QuestionBody::validate`]'s — a violation is a malformed line.
fn parse_question_body(
    map: &serde_json::Map<String, serde_json::Value>,
) -> Result<QuestionBody, String> {
    use serde_json::Value;
    let text = match map.get("text") {
        Some(Value::String(text)) => text.clone(),
        Some(_) => return Err("\"text\" is not a string".to_string()),
        None => return Err("missing \"text\"".to_string()),
    };
    let markdown = |key: &str, value: Option<&Value>| -> Result<Option<String>, String> {
        match value {
            None => Ok(None),
            Some(Value::String(text)) if !text.is_empty() => Ok(Some(text.clone())),
            Some(Value::String(_)) => Err(format!("\"{key}\" is empty (omit it instead)")),
            Some(_) => Err(format!("\"{key}\" is not a string")),
        }
    };
    let context = markdown("context", map.get("context"))?;
    let suggestions = match map.get("suggestions") {
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(index, item)| match item {
                Value::String(text) => Ok(OptionBody {
                    text: text.clone(),
                    detail: None,
                }),
                Value::Object(option) => {
                    if let Some(key) = option.keys().find(|key| *key != "text" && *key != "detail")
                    {
                        return Err(format!("\"suggestions\"[{index}] has unknown key {key:?}"));
                    }
                    let text = match option.get("text") {
                        Some(Value::String(text)) => text.clone(),
                        _ => {
                            return Err(format!("\"suggestions\"[{index}] needs a string \"text\""))
                        }
                    };
                    match markdown("detail", option.get("detail"))? {
                        Some(detail) => Ok(OptionBody {
                            text,
                            detail: Some(detail),
                        }),
                        None => Err(format!(
                            "\"suggestions\"[{index}] is an object without \"detail\" (a \
                             detail-less option is a plain string)"
                        )),
                    }
                }
                _ => Err(
                    "\"suggestions\" holds an item that is neither a string nor an object"
                        .to_string(),
                ),
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err("\"suggestions\" is not an array".to_string()),
        None => return Err("missing \"suggestions\"".to_string()),
    };
    let index = |key: &str| -> Result<Option<i64>, String> {
        match map.get(key) {
            None => Ok(None),
            Some(Value::Number(number)) => number
                .as_i64()
                .filter(|n| *n >= 1)
                .map(Some)
                .ok_or_else(|| format!("\"{key}\" is not a 1-based number")),
            Some(_) => Err(format!("\"{key}\" is not a 1-based number")),
        }
    };
    let flag = |key: &str| -> Result<bool, String> {
        match map.get(key) {
            None => Ok(false),
            Some(Value::Bool(true)) => Ok(true),
            Some(_) => Err(format!("\"{key}\" must be true when present")),
        }
    };
    let body = QuestionBody {
        text,
        context,
        suggestions,
        recommended: index("recommended")?,
        default: index("default")?,
        blocking: flag("blocking")?,
        multiple: flag("multiple")?,
    };
    body.validate()?;
    Ok(body)
}

// --- fold -----------------------------------------------------------------------------

/// One comment as the fold sees it (anchors are the add event's — the
/// database keeps its own re-anchored positions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldComment {
    pub id: String,
    pub created_at: String,
    pub created_n: i64,
    pub date: String,
    pub target: String,
    pub rev: String,
    pub from: String,
    pub to: String,
    pub src: String,
    pub text: String,
    /// `open` | `closed`.
    pub status: String,
    pub deleted_at: Option<String>,
    pub was: Option<String>,
    /// TCK-0137: the add event's `by`.
    pub actor: Option<String>,
}

/// One option as the fold sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldSuggestion {
    pub text: String,
    pub detail: Option<String>,
    pub approved: bool,
}

/// One question as the fold sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldQuestion {
    pub id: String,
    pub date: String,
    pub created_n: i64,
    pub text: String,
    /// TCK-97av: the body's context, recommended/default option (1-based),
    /// and the blocking / multiple-choice flags.
    pub context: Option<String>,
    pub recommended: Option<i64>,
    pub default: Option<i64>,
    pub blocking: bool,
    pub multiple: bool,
    /// Idx order.
    pub suggestions: Vec<FoldSuggestion>,
    /// `open` | `answered` | `resolved`.
    pub status: String,
    pub answer_date: Option<String>,
    pub answer_text: Option<String>,
    pub revised_at: Option<String>,
    pub was: Option<String>,
    /// TCK-0137 actors (the `by` of the add, the latest answer/approve,
    /// the effective resolve, the latest reversal).
    pub asked_by: Option<String>,
    pub answered_by: Option<String>,
    pub resolved_by: Option<String>,
    pub revised_by: Option<String>,
    /// TCK-sydn: the latest effective `question.edit` (`at`, `by`).
    pub edited_at: Option<String>,
    pub edited_by: Option<String>,
    /// TCK-6cbv: the standing clarify request, if any.
    pub clarify: Option<FoldClarify>,
    /// The eid of the last decision event (add/answer/approve/reopen,
    /// unapprove/unanswer, and an edit that cleared approvals) — the
    /// `basis` a resolve written now carries.
    pub last_decision: String,
}

/// A question's clarify flag (TCK-6cbv): the request's note, actor and
/// stamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldClarify {
    pub note: Option<String>,
    pub by: Option<String>,
    pub at: String,
}

/// What [`fold`] produced for one ticket's log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoldState {
    /// Add order.
    pub comments: Vec<FoldComment>,
    /// Add order.
    pub questions: Vec<FoldQuestion>,
    /// `(question id, resolve eid)` of every stale resolve (its basis was
    /// not the question's last decision at its position — a no-op).
    pub stale_resolves: Vec<(String, String)>,
    /// TCK-sydn: `(question id, edit eid)` of every edit that met a
    /// resolved question at its position — a no-op.
    pub stale_edits: Vec<(String, String)>,
}

impl FoldState {
    pub fn comment(&self, id: &str) -> Option<&FoldComment> {
        self.comments.iter().find(|c| c.id == id)
    }

    pub fn question(&self, id: &str) -> Option<&FoldQuestion> {
        self.questions.iter().find(|q| q.id == id)
    }
}

/// Fold a ticket's events (any order, duplicates allowed). The only error
/// is a cross-clone id collision: one id added twice with different
/// content.
pub fn fold(events: &[Event]) -> Result<FoldState, String> {
    let ordered = sort_dedupe(events.iter().cloned());
    let mut state = FoldState::default();
    let mut comments: HashMap<String, (usize, String)> = HashMap::new();
    let mut questions: HashMap<String, (usize, String)> = HashMap::new();
    for event in &ordered {
        match &event.op {
            Op::CommentAdd {
                target,
                rev,
                from,
                to,
                src,
                text,
                was,
            } => {
                if let Some((_, eid)) = comments.get(&event.id) {
                    return Err(collision(&event.id, eid, &event.eid));
                }
                comments.insert(event.id.clone(), (state.comments.len(), event.eid.clone()));
                state.comments.push(FoldComment {
                    id: event.id.clone(),
                    created_at: event.at.clone(),
                    created_n: event.n,
                    date: event.at.clone(),
                    target: target.clone(),
                    rev: rev.clone(),
                    from: from.clone(),
                    to: to.clone(),
                    src: src.clone(),
                    text: text.clone(),
                    status: "open".to_string(),
                    deleted_at: None,
                    was: was.clone(),
                    actor: event.by.clone(),
                });
            }
            Op::CommentEdit { .. } | Op::CommentClose | Op::CommentReopen | Op::CommentRemove => {
                // An event on an unknown entity waits for its add (a later
                // pull) — kept, no effect.
                let Some((index, _)) = comments.get(&event.id) else {
                    continue;
                };
                let Some(comment) = state.comments.get_mut(*index) else {
                    continue;
                };
                if comment.deleted_at.is_some() {
                    continue; // remove is terminal
                }
                match &event.op {
                    Op::CommentEdit { text } => {
                        comment.text = text.clone();
                        comment.date = event.at.clone();
                    }
                    Op::CommentClose => comment.status = "closed".to_string(),
                    Op::CommentReopen => comment.status = "open".to_string(),
                    _ => comment.deleted_at = Some(event.at.clone()),
                }
            }
            Op::QuestionAdd { body, was } => {
                if let Some((_, eid)) = questions.get(&event.id) {
                    return Err(collision(&event.id, eid, &event.eid));
                }
                questions.insert(event.id.clone(), (state.questions.len(), event.eid.clone()));
                state.questions.push(FoldQuestion {
                    id: event.id.clone(),
                    date: event.at.clone(),
                    created_n: event.n,
                    text: body.text.clone(),
                    context: body.context.clone(),
                    recommended: body.recommended,
                    default: body.default,
                    blocking: body.blocking,
                    multiple: body.multiple,
                    suggestions: body
                        .suggestions
                        .iter()
                        .map(|option| FoldSuggestion {
                            text: option.text.clone(),
                            detail: option.detail.clone(),
                            approved: false,
                        })
                        .collect(),
                    status: "open".to_string(),
                    answer_date: None,
                    answer_text: None,
                    revised_at: None,
                    was: was.clone(),
                    asked_by: event.by.clone(),
                    answered_by: None,
                    resolved_by: None,
                    revised_by: None,
                    edited_at: None,
                    edited_by: None,
                    clarify: None,
                    last_decision: event.eid.clone(),
                });
            }
            // TCK-s19b: joined to the status history on read.
            Op::StatusNote { .. } => {}
            Op::QuestionAnswer { .. }
            | Op::QuestionApprove { .. }
            | Op::QuestionResolve { .. }
            | Op::QuestionReopen
            | Op::QuestionEdit { .. }
            | Op::QuestionClarify { .. }
            | Op::QuestionUnclarify
            | Op::QuestionUnapprove { .. }
            | Op::QuestionUnanswer => {
                let Some((index, _)) = questions.get(&event.id) else {
                    continue;
                };
                let Some(question) = state.questions.get_mut(*index) else {
                    continue;
                };
                match &event.op {
                    Op::QuestionAnswer { text } => {
                        // Concurrent reversal: legal where it was written.
                        if question.status == "resolved" {
                            question.revised_at = Some(event.at.clone());
                            question.revised_by = event.by.clone();
                        }
                        question.answered_by = event.by.clone();
                        question.answer_text = Some(text.clone());
                        question.answer_date = Some(event.at.clone());
                        question.status = "answered".to_string();
                        question.last_decision = event.eid.clone();
                        // TCK-6cbv: the human decided — nothing waits on
                        // the agent.
                        question.clarify = None;
                    }
                    Op::QuestionApprove {
                        suggestion,
                        replace,
                    } => {
                        let index = usize::try_from(*suggestion - 1).ok();
                        if index.and_then(|i| question.suggestions.get(i)).is_none() {
                            continue; // out of range: no effect
                        }
                        // TCK-6cbv: the line records the writer's intent —
                        // `replace` (single-choice) clears every slot first;
                        // without it the approve adds (a `multiple`
                        // question, every older line). The fold never
                        // consults `multiple`.
                        for (i, slot) in question.suggestions.iter_mut().enumerate() {
                            if Some(i) == index {
                                slot.approved = true;
                            } else if *replace {
                                slot.approved = false;
                            }
                        }
                        question.clarify = None;
                        if question.status == "resolved" {
                            question.revised_at = Some(event.at.clone());
                            question.revised_by = event.by.clone();
                        }
                        question.answered_by = event.by.clone();
                        question.status = "answered".to_string();
                        question.last_decision = event.eid.clone();
                    }
                    Op::QuestionEdit { body } => {
                        if question.status == "resolved" {
                            state
                                .stale_edits
                                .push((question.id.clone(), event.eid.clone()));
                            continue;
                        }
                        apply_edit(question, body, event);
                        // TCK-6cbv: the agent answered the clarify request.
                        question.clarify = None;
                    }
                    Op::QuestionClarify { note } => {
                        // TCK-6cbv: only an open question waits on context;
                        // after a decision the request is moot (a no-op).
                        if question.status == "open" {
                            question.clarify = Some(FoldClarify {
                                note: note.clone(),
                                by: event.by.clone(),
                                at: event.at.clone(),
                            });
                        }
                    }
                    Op::QuestionUnclarify => question.clarify = None,
                    Op::QuestionUnapprove { suggestion } => {
                        let cleared = match suggestion {
                            Some(n) => match usize::try_from(*n - 1)
                                .ok()
                                .and_then(|i| question.suggestions.get_mut(i))
                            {
                                Some(slot) if slot.approved => {
                                    slot.approved = false;
                                    true
                                }
                                _ => false,
                            },
                            None => {
                                let any = question.suggestions.iter().any(|slot| slot.approved);
                                for slot in &mut question.suggestions {
                                    slot.approved = false;
                                }
                                any
                            }
                        };
                        if cleared {
                            withdraw_decision(question, event);
                        }
                    }
                    Op::QuestionUnanswer => {
                        if question.answer_text.is_some() {
                            question.answer_text = None;
                            question.answer_date = None;
                            withdraw_decision(question, event);
                        }
                    }
                    Op::QuestionResolve { basis } => {
                        if question.status != "answered" {
                            continue; // open: nothing to resolve; resolved: no-op
                        }
                        if *basis == question.last_decision {
                            question.status = "resolved".to_string();
                            question.resolved_by = event.by.clone();
                        } else {
                            state
                                .stale_resolves
                                .push((question.id.clone(), event.eid.clone()));
                        }
                    }
                    _ => {
                        if question.status != "resolved" {
                            continue;
                        }
                        for slot in &mut question.suggestions {
                            slot.approved = false;
                        }
                        question.status = if question.answer_text.is_some() {
                            "answered"
                        } else {
                            "open"
                        }
                        .to_string();
                        question.revised_at = Some(event.at.clone());
                        question.revised_by = event.by.clone();
                        question.resolved_by = None;
                        question.last_decision = event.eid.clone();
                    }
                }
            }
        }
    }
    Ok(state)
}

/// After an effective `question.unapprove` / `question.unanswer`
/// (TCK-6cbv): the status is recomputed (`answered` while an approval or
/// the answer text remains, else `open`) and the event is the last
/// decision. On a resolved question it is the concurrent-reversal rule of
/// `answer`/`approve`: applied, `revised` stamped, the resolve undone.
fn withdraw_decision(question: &mut FoldQuestion, event: &Event) {
    if question.status == "resolved" {
        question.revised_at = Some(event.at.clone());
        question.revised_by = event.by.clone();
    }
    let decided =
        question.answer_text.is_some() || question.suggestions.iter().any(|slot| slot.approved);
    if decided {
        question.status = "answered".to_string();
        question.answered_by = event.by.clone();
    } else {
        question.status = "open".to_string();
        question.answered_by = None;
    }
    question.last_decision = event.eid.clone();
}

/// The `question.edit` fold on an open or answered question (TCK-sydn):
/// the body replaces the question's; approvals are positional, so a
/// changed option list (title or detail) or a `multiple` flip clears
/// every approval and recomputes the status by the reopen rule (answered
/// while a free answer stands, else open) — the edit is then the last
/// decision. The answer text is never touched.
fn apply_edit(question: &mut FoldQuestion, body: &QuestionBody, event: &Event) {
    let same_options = question.multiple == body.multiple
        && question.suggestions.len() == body.suggestions.len()
        && question
            .suggestions
            .iter()
            .zip(&body.suggestions)
            .all(|(old, new)| old.text == new.text && old.detail == new.detail);
    let approved: Vec<bool> = if same_options {
        question
            .suggestions
            .iter()
            .map(|slot| slot.approved)
            .collect()
    } else {
        vec![false; body.suggestions.len()]
    };
    let cleared = !same_options && question.suggestions.iter().any(|slot| slot.approved);
    question.text = body.text.clone();
    question.context = body.context.clone();
    question.recommended = body.recommended;
    question.default = body.default;
    question.blocking = body.blocking;
    question.multiple = body.multiple;
    question.suggestions = body
        .suggestions
        .iter()
        .zip(approved)
        .map(|(option, approved)| FoldSuggestion {
            text: option.text.clone(),
            detail: option.detail.clone(),
            approved,
        })
        .collect();
    question.edited_at = Some(event.at.clone());
    question.edited_by = event.by.clone();
    if cleared {
        question.status = if question.answer_text.is_some() {
            "answered"
        } else {
            "open"
        }
        .to_string();
        question.last_decision = event.eid.clone();
    }
}

// --- backfill (TCK-0131 migration) ------------------------------------------------------

/// A legacy comment row, as the migration reads it (its new id already
/// derived).
#[derive(Debug, Clone)]
pub struct LegacyComment {
    pub id: String,
    pub legacy: Option<String>,
    pub date: String,
    pub target: String,
    pub target_revision: String,
    pub from_lc: String,
    pub to_lc: String,
    pub src_text: String,
    pub text: String,
    pub status: String,
    pub deleted_at: Option<String>,
}

/// A legacy question row with its suggestions.
#[derive(Debug, Clone)]
pub struct LegacyQuestion {
    pub id: String,
    pub legacy: Option<String>,
    pub date: String,
    pub status: String,
    pub text: String,
    pub answer_date: Option<String>,
    pub answer_text: Option<String>,
    pub revised_at: Option<String>,
    /// `(text, approved)`, idx order.
    pub suggestions: Vec<(String, bool)>,
}

/// One planned event before stamping.
struct Draft {
    at: String,
    id: String,
    op: Op,
}

/// Synthesize the minimal event sequence whose fold reproduces one
/// ticket's rows exactly. `comments` and `questions` come in legacy-number
/// order; comment add stamps are clamped (`at(c_k) = min(date_k,
/// at(c_{k+1}))`) so that order survives, with an `edit` restoring a later
/// `date`. Events sharing an `at` get consecutive `n` in generation order.
pub fn backfill_events(comments: &[LegacyComment], questions: &[LegacyQuestion]) -> Vec<Event> {
    let mut drafts: Vec<Draft> = Vec::new();
    // Comment add stamps, clamped backwards.
    let mut add_at: Vec<String> = vec![String::new(); comments.len()];
    let mut next: Option<String> = None;
    for (index, comment) in comments.iter().enumerate().rev() {
        let at = match &next {
            Some(later) if later.as_str() < comment.date.as_str() => later.clone(),
            _ => comment.date.clone(),
        };
        add_at[index] = at.clone();
        next = Some(at);
    }
    for (comment, at) in comments.iter().zip(add_at) {
        drafts.push(Draft {
            at: at.clone(),
            id: comment.id.clone(),
            op: Op::CommentAdd {
                target: comment.target.clone(),
                rev: comment.target_revision.clone(),
                from: comment.from_lc.clone(),
                to: comment.to_lc.clone(),
                src: comment.src_text.clone(),
                text: comment.text.clone(),
                was: comment.legacy.clone(),
            },
        });
        let mut last = at.clone();
        if at != comment.date {
            last = comment.date.clone().max(at);
            drafts.push(Draft {
                at: last.clone(),
                id: comment.id.clone(),
                op: Op::CommentEdit {
                    text: comment.text.clone(),
                },
            });
        }
        if comment.status == "closed" {
            drafts.push(Draft {
                at: last.clone(),
                id: comment.id.clone(),
                op: Op::CommentClose,
            });
        }
        if let Some(deleted) = &comment.deleted_at {
            drafts.push(Draft {
                at: deleted.clone().max(last),
                id: comment.id.clone(),
                op: Op::CommentRemove,
            });
        }
    }
    for question in questions {
        question_drafts(question, &mut drafts);
    }
    seal(drafts)
}

/// The question half of [`backfill_events`]; `basis` values are resolved
/// at sealing time (they name eids).
fn question_drafts(question: &LegacyQuestion, drafts: &mut Vec<Draft>) {
    let id = question.id.clone();
    let push = |drafts: &mut Vec<Draft>, at: &str, op: Op| {
        drafts.push(Draft {
            at: at.to_string(),
            id: id.clone(),
            op,
        })
    };
    // TCK-97av: a backfilled body never uses the new keys.
    push(
        drafts,
        &question.date,
        Op::QuestionAdd {
            body: QuestionBody::plain(
                question.text.clone(),
                question
                    .suggestions
                    .iter()
                    .map(|(t, _)| t.clone())
                    .collect(),
            ),
            was: question.legacy.clone(),
        },
    );
    let mut last = question.date.clone();
    let approvals: Vec<i64> = question
        .suggestions
        .iter()
        .enumerate()
        .filter(|(_, (_, approved))| *approved)
        .map(|(index, _)| index as i64 + 1)
        .collect();
    let answer_at = |last: &str| -> String {
        question
            .answer_date
            .clone()
            .unwrap_or_else(|| last.to_string())
            .max(last.to_string())
    };
    match &question.revised_at {
        None => {
            if let Some(text) = &question.answer_text {
                last = answer_at(&last);
                push(drafts, &last, Op::QuestionAnswer { text: text.clone() });
            }
            for suggestion in &approvals {
                push(
                    drafts,
                    &last,
                    Op::QuestionApprove {
                        suggestion: *suggestion,
                        replace: false,
                    },
                );
            }
            if question.status == "resolved" {
                push(
                    drafts,
                    &last,
                    Op::QuestionResolve {
                        basis: String::new(),
                    },
                );
            }
        }
        Some(revised) => {
            // Before the reopen: something made it answered, then resolved.
            let answered_after = question
                .answer_date
                .as_deref()
                .is_some_and(|date| date > revised.as_str());
            match (&question.answer_text, answered_after) {
                (Some(text), false) => {
                    // The answer of record predates the reopen.
                    last = answer_at(&last).min(revised.clone()).max(last);
                    push(drafts, &last, Op::QuestionAnswer { text: text.clone() });
                }
                (Some(text), true) => {
                    // Answered again after the reopen: a stand-in answer
                    // makes the first resolve land; the real one follows.
                    push(drafts, &last, Op::QuestionAnswer { text: text.clone() });
                }
                (None, _) if !question.suggestions.is_empty() => {
                    push(
                        drafts,
                        &last,
                        Op::QuestionApprove {
                            suggestion: 1,
                            replace: false,
                        },
                    );
                }
                (None, _) => {}
            }
            push(
                drafts,
                &last,
                Op::QuestionResolve {
                    basis: String::new(),
                },
            );
            last = revised.clone().max(last);
            push(drafts, &last, Op::QuestionReopen);
            if let (Some(text), true) = (&question.answer_text, answered_after) {
                last = answer_at(&last);
                push(drafts, &last, Op::QuestionAnswer { text: text.clone() });
            }
            for suggestion in &approvals {
                push(
                    drafts,
                    &last,
                    Op::QuestionApprove {
                        suggestion: *suggestion,
                        replace: false,
                    },
                );
            }
            if question.status == "resolved" {
                push(
                    drafts,
                    &last,
                    Op::QuestionResolve {
                        basis: String::new(),
                    },
                );
            }
        }
    }
}

/// Stable-sort drafts by `at`, assign `n` per equal `at`, compute eids —
/// filling each resolve's `basis` with the entity's last decision eid.
fn seal(mut drafts: Vec<Draft>) -> Vec<Event> {
    // Stable: generation order survives within one `at`.
    drafts.sort_by(|a, b| a.at.cmp(&b.at));
    let mut out: Vec<Event> = Vec::with_capacity(drafts.len());
    let mut last_decision: HashMap<String, String> = HashMap::new();
    let mut sequence = eventlog::Sequencer::default();
    for draft in drafts {
        let n = sequence.next(&draft.at);
        let op = match draft.op {
            Op::QuestionResolve { .. } => Op::QuestionResolve {
                basis: last_decision.get(&draft.id).cloned().unwrap_or_default(),
            },
            other => other,
        };
        let decision = matches!(
            op,
            Op::QuestionAdd { .. }
                | Op::QuestionAnswer { .. }
                | Op::QuestionApprove { .. }
                | Op::QuestionReopen
        );
        // v1: a re-run on any clone, of any release, reproduces the line.
        let event = Event::with_version(BACKFILL_LOG_VERSION, &draft.at, n, &draft.id, None, op);
        if decision {
            last_decision.insert(draft.id.clone(), event.eid.clone());
        }
        out.push(event);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_comment(at: &str, n: i64, id: &str, text: &str) -> Event {
        Event::new(
            at,
            n,
            id,
            None,
            Op::CommentAdd {
                target: "desc".into(),
                rev: "0123456789abcdef".into(),
                from: "L1-C1".into(),
                to: "L1-C5".into(),
                src: "Some\n\"quoted\"".into(),
                text: text.into(),
                was: None,
            },
        )
    }

    fn add_question(at: &str, n: i64, id: &str) -> Event {
        Event::new(
            at,
            n,
            id,
            None,
            Op::QuestionAdd {
                body: QuestionBody::plain("Which?".into(), vec!["a".into(), "b".into()]),
                was: None,
            },
        )
    }

    const T0: &str = "2026-11-13T10:00:00Z";
    const T1: &str = "2026-11-13T10:00:01Z";
    const T2: &str = "2026-11-13T10:00:02Z";
    const T3: &str = "2026-11-13T10:00:03Z";

    #[test]
    fn codec_round_trips_and_eid_verifies() {
        let event = add_comment(T0, 0, "c-7k2m9xq", "tab\there é \u{1}");
        let line = event.line();
        assert!(line.ends_with('\n'));
        assert!(line.starts_with("{\"v\":2,\"eid\":\""));
        assert!(line.contains("\"by\":null,\"target\":\"desc\""));
        let parsed = parse_line(line.trim_end_matches('\n')).unwrap();
        assert_eq!(parsed, event);
        // A reordered-but-equal object still verifies (content addressing).
        let value: serde_json::Value = serde_json::from_str(line.trim_end()).unwrap();
        let pretty = serde_json::to_string(&value).unwrap();
        assert_eq!(parse_line(&pretty).unwrap(), event);
        // A mangled payload fails verification.
        let mangled = line.replace("tab", "TAB");
        assert!(parse_line(mangled.trim_end())
            .unwrap_err()
            .contains("mangled"));
    }

    #[test]
    fn strict_parse_rejects_unknown_keys_newer_versions_and_truncation() {
        let line = add_comment(T0, 0, "c-7k2m9xq", "x").line();
        let extra = line.replacen("\"by\":null", "\"by\":null,\"mood\":\"happy\"", 1);
        assert!(parse_line(extra.trim_end())
            .unwrap_err()
            .contains("unknown key"));
        let newer = line.replacen("{\"v\":2", "{\"v\":4", 1);
        assert!(parse_line(newer.trim_end())
            .unwrap_err()
            .contains("newer ticket"));
        let truncated = &line[..line.len() - 1];
        assert!(parse_log(truncated.as_bytes())
            .unwrap_err()
            .contains("trailing newline"));
        assert!(parse_log(b"not json\n").unwrap_err().contains("line 1"));
        let mut bad_op = line.replacen("comment.add", "comment.pin", 1);
        bad_op.truncate(bad_op.len() - 1);
        assert!(parse_line(&bad_op).is_err());
        // `by` may be omitted or a string (TCK-0137's slot).
        let omitted = line.replacen(",\"by\":null", "", 1);
        assert!(parse_line(omitted.trim_end()).is_ok());
    }

    #[test]
    fn markers_and_duplicates_fold_like_a_union() {
        let a = add_comment(T0, 0, "c-aaaaaaa", "A");
        let b = add_comment(T1, 0, "c-bbbbbbb", "B");
        let text = format!(
            "<<<<<<< HEAD\n{}=======\n{}{}>>>>>>> theirs\n",
            a.line(),
            b.line(),
            a.line()
        );
        let parsed = parse_log(text.as_bytes()).unwrap();
        assert!(parsed.noncanonical);
        assert_eq!(parsed.events.len(), 3);
        let state = fold(&parsed.events).unwrap();
        assert_eq!(state.comments.len(), 2);
        // Order-independent.
        let mut reversed = parsed.events.clone();
        reversed.reverse();
        assert_eq!(fold(&reversed).unwrap(), state);
    }

    #[test]
    fn id_collision_is_an_error() {
        let a = add_comment(T0, 0, "c-aaaaaaa", "A");
        let b = add_comment(T1, 0, "c-aaaaaaa", "other");
        assert!(fold(&[a, b]).unwrap_err().contains("collision"));
    }

    fn q(op: Op, at: &str, n: i64) -> Event {
        Event::new(at, n, "q-qqqqqqq", None, op)
    }

    #[test]
    fn answer_and_concurrent_resolve_both_orders() {
        let add = add_question(T0, 0, "q-qqqqqqq");
        let first = q(
            Op::QuestionAnswer {
                text: "first".into(),
            },
            T1,
            0,
        );
        // B resolves having seen `first`; A answers again concurrently.
        let resolve = q(
            Op::QuestionResolve {
                basis: first.eid.clone(),
            },
            T2,
            1,
        );
        let early = q(Op::QuestionAnswer { text: "A".into() }, T2, 0);
        let late = q(Op::QuestionAnswer { text: "A".into() }, T3, 0);
        // Resolve sorts before A's answer: answered with A's text, revised.
        let state = fold(&[add.clone(), first.clone(), resolve.clone(), late.clone()]).unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "answered");
        assert_eq!(question.answer_text.as_deref(), Some("A"));
        assert_eq!(question.revised_at.as_deref(), Some(T3));
        assert!(state.stale_resolves.is_empty());
        // A's answer sorts before the resolve: the resolve is stale.
        let state = fold(&[add, first, early.clone(), resolve.clone()]).unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "answered");
        assert_eq!(question.answer_text.as_deref(), Some("A"));
        assert_eq!(question.revised_at, None);
        assert_eq!(
            state.stale_resolves,
            vec![("q-qqqqqqq".to_string(), resolve.eid)]
        );
        let _ = early;
    }

    #[test]
    fn approve_and_concurrent_reopen() {
        let add = add_question(T0, 0, "q-qqqqqqq");
        let approve1 = q(
            Op::QuestionApprove {
                suggestion: 1,
                replace: false,
            },
            T1,
            0,
        );
        let resolve = q(
            Op::QuestionResolve {
                basis: approve1.eid.clone(),
            },
            T1,
            1,
        );
        let reopen = q(Op::QuestionReopen, T2, 0);
        let approve2 = q(
            Op::QuestionApprove {
                suggestion: 2,
                replace: false,
            },
            T2,
            0,
        );
        let state = fold(&[
            add.clone(),
            approve1.clone(),
            resolve.clone(),
            reopen.clone(),
            approve2.clone(),
        ])
        .unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        // Whatever sorts first, a later approval is never lost.
        let approved: Vec<bool> = question.suggestions.iter().map(|s| s.approved).collect();
        assert!(approved.contains(&true));
        assert_eq!(question.status, "answered");
    }

    #[test]
    fn comment_close_reopen_and_remove_edit() {
        let add = add_comment(T0, 0, "c-ccccccc", "x");
        let close = Event::new(T1, 0, "c-ccccccc", None, Op::CommentClose);
        let reopen = Event::new(T1, 1, "c-ccccccc", None, Op::CommentReopen);
        let state = fold(&[add.clone(), close.clone(), reopen.clone()]).unwrap();
        assert_eq!(state.comments[0].status, "open");
        let remove = Event::new(T2, 0, "c-ccccccc", None, Op::CommentRemove);
        let edit = Event::new(
            T3,
            0,
            "c-ccccccc",
            None,
            Op::CommentEdit {
                text: "late".into(),
            },
        );
        let state = fold(&[add, remove, edit]).unwrap();
        assert_eq!(state.comments[0].text, "x");
        assert_eq!(state.comments[0].deleted_at.as_deref(), Some(T2));
    }

    #[test]
    fn events_on_unknown_entities_wait() {
        let close = Event::new(T1, 0, "c-ccccccc", None, Op::CommentClose);
        assert!(fold(&[close]).unwrap().comments.is_empty());
    }

    #[test]
    fn next_stamp_follows_the_newest_event() {
        let events = vec![
            (T2.to_string(), 0),
            (T2.to_string(), 1),
            (T0.to_string(), 0),
        ];
        assert_eq!(next_stamp(&events, "", T1), (T2.to_string(), 2));
        assert_eq!(next_stamp(&events, T3, T1), (T3.to_string(), 0));
        assert_eq!(next_stamp(&[], "", T1), (T1.to_string(), 0));
    }

    #[test]
    fn id_shapes() {
        assert!(is_legacy_id("c-000123"));
        assert!(is_legacy_id("q-1000000"));
        assert!(!is_legacy_id("c-00012"));
        assert!(is_hash_id("c-7k2m9xq"));
        assert!(!is_hash_id("c-1234567"));
        assert!(!is_hash_id("c-7k2m9x"));
        // The whole alphabet's rule, not the 22 letters of a ticket id
        // (TCK-xm9z), which would grow from 35,315.
        assert_eq!(id_len(1), 7);
        assert_eq!(id_len(131_071), 7);
        assert_eq!(id_len(131_072), 8);
        let id = derive_id("c", "TCK-k3v9", "c-000001", T0, "x", 7, &|_| false);
        assert!(is_hash_id(&id), "{id}");
        assert_eq!(
            id,
            derive_id("c", "TCK-k3v9", "c-000001", T0, "x", 7, &|_| false)
        );
        let other = derive_id("c", "TCK-k3v9", "c-000001", T0, "x", 7, &|candidate| {
            candidate == id
        });
        assert_ne!(other, id);
    }

    fn legacy_question(
        status: &str,
        answer: Option<(&str, &str)>,
        revised: Option<&str>,
        approved: &[bool],
    ) -> LegacyQuestion {
        LegacyQuestion {
            id: "q-qqqqqqq".into(),
            legacy: Some("q-000001".into()),
            date: T0.into(),
            status: status.into(),
            text: "Which?".into(),
            answer_date: answer.map(|(d, _)| d.to_string()),
            answer_text: answer.map(|(_, t)| t.to_string()),
            revised_at: revised.map(str::to_string),
            suggestions: approved
                .iter()
                .enumerate()
                .map(|(i, a)| (format!("s{i}"), *a))
                .collect(),
        }
    }

    fn assert_question_round_trip(row: &LegacyQuestion) {
        let events = backfill_events(&[], std::slice::from_ref(row));
        let state = fold(&events).unwrap();
        let folded = state.question(&row.id).unwrap();
        assert_eq!(folded.status, row.status, "{row:?}\n{events:#?}");
        assert_eq!(folded.date, row.date);
        assert_eq!(folded.answer_text, row.answer_text, "{row:?}");
        assert_eq!(folded.answer_date, row.answer_date, "{row:?}");
        assert_eq!(folded.revised_at, row.revised_at, "{row:?}\n{events:#?}");
        let suggestions: Vec<(String, bool)> = folded
            .suggestions
            .iter()
            .map(|s| (s.text.clone(), s.approved))
            .collect();
        assert_eq!(suggestions, row.suggestions, "{row:?}");
        assert!(state.stale_resolves.is_empty());
    }

    #[test]
    fn backfill_folds_back_to_every_reachable_question_shape() {
        let t5 = "2026-11-13T10:00:05Z";
        let t9 = "2026-11-13T10:00:09Z";
        let cases = [
            legacy_question("open", None, None, &[false, false]),
            legacy_question("answered", Some((T1, "yes")), None, &[false, false]),
            legacy_question("answered", None, None, &[true, false]),
            legacy_question("answered", Some((T1, "yes")), None, &[true, true]),
            legacy_question("resolved", Some((T1, "yes")), None, &[]),
            legacy_question("resolved", None, None, &[false, true]),
            // Reopened: answer before the reopen, kept.
            legacy_question("answered", Some((T1, "yes")), Some(t5), &[false, false]),
            // Reopened, then re-approved and resolved again.
            legacy_question("resolved", Some((T1, "yes")), Some(t5), &[true, false]),
            // Reopened, then answered again after the reopen.
            legacy_question("answered", Some((t9, "later")), Some(t5), &[]),
            legacy_question("resolved", Some((t9, "later")), Some(t5), &[false, true]),
            // Reopened with no answer: back to open (approvals cleared).
            legacy_question("open", None, Some(t5), &[false, false]),
            legacy_question("resolved", None, Some(t5), &[true, false]),
        ];
        for row in &cases {
            assert_question_round_trip(row);
        }
    }

    #[test]
    fn backfill_folds_back_comments_and_keeps_legacy_order() {
        let comment = |id: &str, date: &str, status: &str, deleted: Option<&str>| LegacyComment {
            id: id.into(),
            legacy: Some("c-000001".into()),
            date: date.into(),
            target: "desc".into(),
            target_revision: "rev".into(),
            from_lc: "L1-C1".into(),
            to_lc: "L1-C2".into(),
            src_text: "x".into(),
            text: format!("text {id}"),
            status: status.into(),
            deleted_at: deleted.map(str::to_string),
        };
        // c1 was edited after c2 was created: its add clamps to c2's date.
        let rows = vec![
            comment("c-1aaaaaa", T3, "closed", None),
            comment("c-2aaaaaa", T1, "open", Some(T2)),
            comment("c-3aaaaaa", T1, "open", None),
        ];
        let events = backfill_events(&rows, &[]);
        let state = fold(&events).unwrap();
        for row in &rows {
            let folded = state.comment(&row.id).unwrap();
            assert_eq!(folded.date, row.date);
            assert_eq!(folded.status, row.status);
            assert_eq!(folded.deleted_at, row.deleted_at);
            assert_eq!(folded.text, row.text);
        }
        let order: Vec<(&str, i64, &str)> = state
            .comments
            .iter()
            .map(|c| (c.created_at.as_str(), c.created_n, c.id.as_str()))
            .collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted);
        assert_eq!(
            sorted.iter().map(|(_, _, id)| *id).collect::<Vec<_>>(),
            ["c-1aaaaaa", "c-2aaaaaa", "c-3aaaaaa"]
        );
        // Deterministic.
        assert_eq!(events, backfill_events(&rows, &[]));
    }

    // --- TCK-97av: the v2 format and the rich question body --------------------------

    /// Real lines written by earlier releases (copied from a v1 log): a
    /// backfilled question's add/answer/resolve, a plain add with an actor,
    /// and a comment add.
    const V1_LINES: [&str; 5] = [
        r#"{"v":1,"eid":"e8b3f3f8c88b47c9","at":"2026-08-29T09:18:51Z","n":0,"op":"question.add","id":"q-0k21ykk","by":null,"text":"probe","suggestions":["a"],"was":"q-000008"}"#,
        r#"{"v":1,"eid":"14371c8c20bae975","at":"2026-08-29T09:19:08Z","n":0,"op":"question.answer","id":"q-0k21ykk","by":null,"text":"Format probe while learning the suggestions shape — not a real question; resolving."}"#,
        r#"{"v":1,"eid":"69b33b6cf01911ff","at":"2026-08-29T09:19:08Z","n":1,"op":"question.resolve","id":"q-0k21ykk","by":null,"basis":"14371c8c20bae975"}"#,
        r#"{"v":1,"eid":"889000c300be45d1","at":"2026-11-14T18:15:56Z","n":2,"op":"question.add","id":"q-rq5s5ca","by":"Boyd","text":"May an edit change the suggestions, or only the question text?","suggestions":["Text and suggestions (suggestions replaced wholesale, like add)","Text only; suggestions stay as asked"]}"#,
        r#"{"v":1,"eid":"dd34e263a892e848","at":"2026-09-10T10:04:12Z","n":0,"op":"comment.add","id":"c-cytbnsh","by":null,"target":"desc","rev":"21d060c3e75ea1e1","from":"L2-C1","to":"L2-C80","src":"We should at leave invert that to have the title/description on top of the page","text":"Ruled 2026-09-10 (Boyd): minimal inversion only — the broader narrow-viewport rethink and the collapse variant are out of scope. Spec is set (90 lines): delete the `order: -1` stacked override (`Detail.svelte:1383-1393`), keep the ≤45rem sticky Save bar, rewrite the `mobile.spec.ts` stacked-detail assertions. Supersedes TCK-0078 R6's ordering clause only.","was":"c-000006"}"#,
    ];

    #[test]
    fn v1_lines_parse_verify_and_re_render_byte_identical() {
        let mut log = String::new();
        for line in V1_LINES {
            let event = parse_line(line).unwrap_or_else(|err| panic!("{err}: {line}"));
            assert_eq!(event.v, 1);
            assert_eq!(
                event.line(),
                format!("{line}\n"),
                "byte-identical re-render"
            );
            assert_eq!(event.compute_eid(), event.eid);
            log.push_str(line);
            log.push('\n');
        }
        // A v2 line appended after them leaves every v1 line as it was.
        let fresh = add_question(T0, 0, "q-qqqqqqq");
        assert_eq!(fresh.v, BASE_LOG_VERSION);
        log.push_str(&fresh.line());
        let parsed = parse_log(log.as_bytes()).unwrap();
        let rendered: String = parsed.events.iter().map(Event::line).collect();
        assert_eq!(rendered, log);
        let state = fold(&parsed.events).unwrap();
        let probe = state.question("q-0k21ykk").unwrap();
        assert_eq!(probe.status, "resolved");
        assert_eq!(probe.context, None);
        assert!(!probe.blocking && !probe.multiple);
        assert_eq!(
            state.question("q-rq5s5ca").unwrap().asked_by.as_deref(),
            Some("Boyd")
        );
    }

    /// TCK-s19b: a v3 line beside v2 ones; each keeps its own version, and a
    /// comment or question is still written at v2.
    #[test]
    fn a_status_note_is_v3_and_leaves_every_other_op_at_v2() {
        let op = Op::StatusNote {
            text: "waits on \"the\" API".into(),
        };
        let note = Event::new(T1, 0, &format!("doing@{T0}"), Some("Boyd".into()), op);
        assert_eq!(
            note.line(),
            format!(
                "{{\"v\":3,\"eid\":\"{}\",\"at\":\"{T1}\",\"n\":0,\"op\":\"status.note\",\
                 \"id\":\"doing@{T0}\",\"by\":\"Boyd\",\"text\":\"waits on \\\"the\\\" API\"}}\n",
                note.eid
            )
        );
        let comment = add_comment(T0, 0, "c-7k2m9xq", "x");
        let question = add_question(T0, 1, "q-qqqqqqq");
        assert_eq!((comment.v, question.v), (2, 2));
        let log = eventlog::render_log(&[comment, question, note.clone()]);
        let parsed = parse_log(log.as_bytes()).unwrap();
        assert_eq!(eventlog::render_log(&parsed.events), log, "byte-identical");
        // The fold has no state for it.
        let state = fold(&parsed.events).unwrap();
        assert_eq!(state, fold(&parsed.events[..2]).unwrap());
    }

    fn add_to(target: &str) -> Op {
        Op::CommentAdd {
            target: target.into(),
            rev: "0123456789abcdef".into(),
            from: "L1-C1".into(),
            to: "L1-C5".into(),
            src: "Some".into(),
            text: "why?".into(),
            was: None,
        }
    }

    /// TCK-5mw7: only the comment on the report is a v3 line; the ops on it
    /// and the comments beside it stay at v2.
    #[test]
    fn a_comment_on_the_report_is_v3_and_every_other_comment_line_is_v2() {
        let new = |n: i64, op: Op| Event::new(T1, n, "c-7k2m9xq", None, op);
        let add = new(0, add_to("report"));
        assert_eq!(
            add.line(),
            format!(
                "{{\"v\":3,\"eid\":\"{}\",\"at\":\"{T1}\",\"n\":0,\"op\":\"comment.add\",\
                 \"id\":\"c-7k2m9xq\",\"by\":null,\"target\":\"report\",\
                 \"rev\":\"0123456789abcdef\",\"from\":\"L1-C1\",\"to\":\"L1-C5\",\
                 \"src\":\"Some\",\"text\":\"why?\"}}\n",
                add.eid
            )
        );
        for op in [
            add_to("desc"),
            add_to("spec"),
            Op::CommentEdit { text: "x".into() },
            Op::CommentClose,
            Op::CommentReopen,
            Op::CommentRemove,
        ] {
            assert_eq!(new(1, op).v, 2);
        }
        let log = eventlog::render_log(&[add, new(1, Op::CommentClose)]);
        let parsed = parse_log(log.as_bytes()).unwrap();
        assert_eq!(eventlog::render_log(&parsed.events), log, "byte-identical");
        let state = fold(&parsed.events).unwrap();
        assert_eq!(state.comments[0].target, "report");
        assert_eq!(state.comments[0].status, "closed");
    }

    #[test]
    fn a_report_comment_below_v3_and_an_unknown_target_are_malformed() {
        let line =
            |v: u64, target: &str| Event::with_version(v, T1, 0, "c-7k2m9xq", None, add_to(target));
        let parse = |event: Event| parse_line(event.line().trim_end());
        for v in [1, 2, 3] {
            assert!(parse(line(v, "desc")).is_ok(), "desc at v{v}");
            assert!(parse(line(v, "spec")).is_ok(), "spec at v{v}");
            let err = parse(line(v, "title")).unwrap_err();
            assert!(err.contains("must be desc, spec or report"), "{err}");
        }
        assert!(parse(line(3, "report")).is_ok());
        for v in [1, 2] {
            let err = parse(line(v, "report")).unwrap_err();
            assert!(err.contains("needs event format v3"), "{err}");
        }
    }

    /// The reader of a build from before v3: this build's parser with its
    /// highest version capped.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct V2Op(Op);

    impl LogOp for V2Op {
        const FILE: &'static str = DISCUSSION_LOG;
        const VERSION: u64 = 2;

        fn min_version(&self) -> u64 {
            self.0.min_version()
        }

        fn name(&self) -> &'static str {
            self.0.name()
        }

        fn payload(&self) -> String {
            self.0.payload()
        }

        fn parse(
            version: u64,
            name: &str,
            map: &Map<String, Value>,
        ) -> Result<(V2Op, &'static [&'static str]), String> {
            Op::parse(version, name, map).map(|(op, keys)| (V2Op(op), keys))
        }

        fn check_id(&self, id: &str) -> Result<(), String> {
            self.0.check_id(id)
        }
    }

    #[test]
    fn a_build_that_reads_v2_refuses_only_a_log_with_a_report_comment() {
        let spec = Event::new(T0, 0, "c-aaaaaaa", None, add_to("spec")).line();
        let report = Event::new(T1, 0, "c-7k2m9xq", None, add_to("report")).line();
        assert!(eventlog::parse_log::<V2Op>(spec.as_bytes()).is_ok());
        let err = eventlog::parse_log::<V2Op>(format!("{spec}{report}").as_bytes()).unwrap_err();
        assert!(
            err.contains(
                "line 2: written by a newer ticket (event format v3; this build reads v2) — \
                 upgrade ticket"
            ),
            "{err}"
        );
    }

    #[test]
    fn a_malformed_status_note_is_refused() {
        let line = |v: u64, id: &str, text: &str| {
            let op = Op::StatusNote { text: text.into() };
            Event::with_version(v, T1, 0, id, None, op).line()
        };
        let id = format!("doing@{T0}");
        assert!(parse_line(line(3, &id, "why").trim_end()).is_ok());
        // Longer than a command accepts: the log does not mind.
        assert!(parse_line(line(3, &id, &"x".repeat(5000)).trim_end()).is_ok());
        let cases = [
            (line(2, &id, "why"), "needs event format v3"),
            (line(1, &id, "why"), "needs event format v3"),
            (line(3, "c-7k2m9xq", "why"), "is not a status entry"),
            (
                line(3, &format!("nope@{T0}"), "why"),
                "is not a status entry",
            ),
            (line(3, "doing@yesterday", "why"), "is not a status entry"),
            (line(3, &id, ""), "not one line"),
            (line(3, &id, " why"), "not one line"),
            (line(3, &id, "a\nb"), "not one line"),
            (
                line(3, &id, "why").replacen("\"text\"", "\"text\":\"a\",\"was\"", 1),
                "unknown key",
            ),
        ];
        for (line, want) in cases {
            let err = parse_line(line.trim_end()).unwrap_err();
            assert!(err.contains(want), "{err}: {line}");
        }
    }

    #[test]
    fn new_events_are_v2_and_a_plain_payload_is_unchanged() {
        let event = add_question(T0, 0, "q-qqqqqqq");
        assert_eq!(event.v, 2);
        let line = event.line();
        assert_eq!(
            line,
            format!(
                "{{\"v\":2,\"eid\":\"{}\",\"at\":\"{T0}\",\"n\":0,\"op\":\"question.add\",\
                 \"id\":\"q-qqqqqqq\",\"by\":null,\"text\":\"Which?\",\"suggestions\":[\"a\",\"b\"]}}\n",
                event.eid
            )
        );
        // The same event at v1 differs only in `v` (and so in its eid).
        let v1 = Event::with_version(1, T0, 0, "q-qqqqqqq", None, event.op.clone());
        assert_ne!(v1.eid, event.eid);
        assert_eq!(
            v1.line()
                .replacen(&v1.eid, &event.eid, 1)
                .replacen("\"v\":1", "\"v\":2", 1),
            line
        );
        assert_eq!(add_comment(T0, 0, "c-7k2m9xq", "x").v, 2);
    }

    #[test]
    fn backfill_stamps_v1_and_reproduces_a_previous_release() {
        let legacy = LegacyQuestion {
            id: "q-0k21ykk".into(),
            legacy: Some("q-000008".into()),
            date: "2026-08-29T09:18:51Z".into(),
            status: "resolved".into(),
            text: "probe".into(),
            answer_date: Some("2026-08-29T09:19:08Z".into()),
            answer_text: Some(
                "Format probe while learning the suggestions shape — not a real question; \
                 resolving."
                    .into(),
            ),
            revised_at: None,
            suggestions: vec![("a".into(), false)],
        };
        let events = backfill_events(&[], &[legacy]);
        assert!(events.iter().all(|event| event.v == BACKFILL_LOG_VERSION));
        let lines: Vec<String> = events.iter().map(Event::line).collect();
        let expected: Vec<String> = V1_LINES[..3].iter().map(|l| format!("{l}\n")).collect();
        assert_eq!(lines, expected, "the eids an earlier release wrote");
    }

    fn rich_body() -> QuestionBody {
        QuestionBody {
            text: "Which cache?".into(),
            context: Some("Why:\n\n- reads dominate".into()),
            suggestions: vec![
                OptionBody {
                    text: "LRU".into(),
                    detail: Some("Simple.\n\n| a | b |".into()),
                },
                OptionBody {
                    text: "None".into(),
                    detail: None,
                },
            ],
            recommended: Some(1),
            default: Some(2),
            blocking: true,
            multiple: true,
        }
    }

    #[test]
    fn rich_question_add_round_trips_in_canonical_key_order() {
        let event = Event::new(
            T0,
            0,
            "q-qqqqqqq",
            Some("Ada".into()),
            Op::QuestionAdd {
                body: rich_body(),
                was: None,
            },
        );
        let line = event.line();
        let tail = line.split_once("\"by\":\"Ada\"").unwrap().1;
        assert_eq!(
            tail,
            ",\"text\":\"Which cache?\",\"context\":\"Why:\\n\\n- reads dominate\",\
             \"suggestions\":[{\"text\":\"LRU\",\"detail\":\"Simple.\\n\\n| a | b |\"},\"None\"],\
             \"recommended\":1,\"default\":2,\"blocking\":true,\"multiple\":true}\n"
        );
        let parsed = parse_line(line.trim_end()).unwrap();
        assert_eq!(parsed, event);
        let state = fold(&[parsed]).unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(
            question.context.as_deref(),
            Some("Why:\n\n- reads dominate")
        );
        assert_eq!(question.recommended, Some(1));
        assert_eq!(question.default, Some(2));
        assert!(question.blocking && question.multiple);
        assert_eq!(
            question.suggestions[0].detail.as_deref(),
            Some("Simple.\n\n| a | b |")
        );
        assert_eq!(question.suggestions[1].detail, None);
        // TCK-6cbv: approve adds on a multiple question (no `replace`).
        let one = q(
            Op::QuestionApprove {
                suggestion: 1,
                replace: false,
            },
            T1,
            0,
        );
        let two = q(
            Op::QuestionApprove {
                suggestion: 2,
                replace: false,
            },
            T1,
            1,
        );
        let state = fold(&[event, one, two]).unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert!(question.suggestions.iter().all(|s| s.approved));
    }

    #[test]
    fn the_parser_rejects_bad_versions_and_non_canonical_rich_shapes() {
        let line = Event::new(
            T0,
            0,
            "q-qqqqqqq",
            None,
            Op::QuestionAdd {
                body: rich_body(),
                was: None,
            },
        )
        .line();
        let line = line.trim_end();
        let zero = line.replacen("{\"v\":2", "{\"v\":0", 1);
        assert!(parse_line(&zero)
            .unwrap_err()
            .contains("unknown event format v0"));
        let four = line.replacen("{\"v\":2", "{\"v\":4", 1);
        let err = parse_line(&four).unwrap_err();
        assert!(
            err.contains("written by a newer ticket (event format v4; this build reads v3)"),
            "{err}"
        );
        let cases = [
            (
                line.replacen(",\"detail\":\"Simple.\\n\\n| a | b |\"", "", 1),
                "without \"detail\"",
            ),
            (
                line.replacen(
                    "\"detail\":\"Simple.\\n\\n| a | b |\"",
                    "\"detail\":null",
                    1,
                ),
                "\"detail\" is not a string",
            ),
            (
                line.replacen("\"blocking\":true", "\"blocking\":false", 1),
                "\"blocking\" must be true",
            ),
            (
                line.replacen(
                    "\"context\":\"Why:\\n\\n- reads dominate\"",
                    "\"context\":\"\"",
                    1,
                ),
                "\"context\" is empty",
            ),
            (
                line.replacen("\"default\":2", "\"default\":3", 1),
                "default 3 is out of range — the question has 2 suggestions",
            ),
            (
                line.replacen("\"recommended\":1", "\"recommended\":0", 1),
                "\"recommended\" is not a 1-based number",
            ),
            (
                line.replacen(",\"None\"]", "]", 1)
                    .replacen(",\"default\":2", "", 1),
                "multiple needs at least 2 suggestions (1 given)",
            ),
            (
                line.replacen("{\"text\":\"LRU\"", "{\"mood\":1,\"text\":\"LRU\"", 1),
                "unknown key \"mood\"",
            ),
            (line.replacen("\"LRU\"", "7", 1), "needs a string \"text\""),
        ];
        for (edited, expected) in cases {
            let err = parse_line(&edited).unwrap_err();
            assert!(
                err.contains(expected),
                "{expected:?} not in {err:?}\n{edited}"
            );
        }
        // No suggestions at all: `default` has nothing to name.
        let bare = Event::new(
            T0,
            0,
            "q-qqqqqqq",
            None,
            Op::QuestionAdd {
                body: QuestionBody::plain("x".into(), vec![]),
                was: None,
            },
        )
        .line()
        .replacen("\"suggestions\":[]", "\"suggestions\":[],\"default\":1", 1);
        // (Shape errors precede the eid check, so the stale eid is not judged.)
        assert!(parse_line(&bare)
            .unwrap_err()
            .contains("default needs suggestions"));
    }

    #[test]
    fn a_v1_line_may_carry_the_new_keys() {
        // No binary writes one, but the key set is shared across versions.
        let event = Event::with_version(
            1,
            T0,
            0,
            "q-qqqqqqq",
            None,
            Op::QuestionAdd {
                body: rich_body(),
                was: None,
            },
        );
        let parsed = parse_line(event.line().trim_end()).unwrap();
        assert_eq!(parsed.v, 1);
        assert_eq!(parsed, event);
    }

    // --- question.edit (TCK-sydn) ------------------------------------------------------

    fn edit(body: QuestionBody, at: &str, n: i64) -> Event {
        Event::new(
            at,
            n,
            "q-qqqqqqq",
            Some("agent".into()),
            Op::QuestionEdit { body },
        )
    }

    /// `add_question`'s body (`Which?` with options a, b).
    fn which() -> QuestionBody {
        QuestionBody::plain("Which?".into(), vec!["a".into(), "b".into()])
    }

    fn approvals(state: &FoldState) -> Vec<bool> {
        state
            .question("q-qqqqqqq")
            .unwrap()
            .suggestions
            .iter()
            .map(|s| s.approved)
            .collect()
    }

    #[test]
    fn question_edit_round_trips_as_a_v2_line_in_the_add_key_order() {
        let event = edit(rich_body(), T1, 0);
        let line = event.line();
        assert!(line.starts_with("{\"v\":2,"), "{line}");
        let tail = line.split_once("\"by\":\"agent\"").unwrap().1;
        assert!(
            tail.starts_with(",\"text\":") && !tail.contains("\"was\""),
            "{tail}"
        );
        // The add's payload, key for key (minus `was`).
        let add = Event::new(
            T1,
            0,
            "q-qqqqqqq",
            Some("agent".into()),
            Op::QuestionAdd {
                body: rich_body(),
                was: None,
            },
        )
        .line();
        assert_eq!(tail, add.split_once("\"by\":\"agent\"").unwrap().1);
        let parsed = parse_line(line.trim_end()).unwrap();
        assert_eq!(parsed, event);
        // The eid is stable: rebuilding the same event gives the same line.
        assert_eq!(edit(rich_body(), T1, 0).eid, event.eid);
        // `was` is not an edit key; the body's ranges are the add's.
        let with_was = line.replacen("\"text\":", "\"was\":\"q-000001\",\"text\":", 1);
        assert!(parse_line(with_was.trim_end())
            .unwrap_err()
            .contains("unknown key \"was\""));
        let out_of_range = line.replacen("\"default\":2", "\"default\":9", 1);
        assert!(parse_line(out_of_range.trim_end())
            .unwrap_err()
            .contains("out of range"));
    }

    #[test]
    fn an_edit_replaces_the_body_and_stamps_edited() {
        let add = add_question(T0, 0, "q-qqqqqqq");
        let body = rich_body();
        let state = fold(&[add, edit(body.clone(), T1, 0)]).unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.text, body.text);
        assert_eq!(question.context, body.context);
        assert_eq!(question.recommended, body.recommended);
        assert_eq!(question.default, body.default);
        assert_eq!(question.blocking, body.blocking);
        assert_eq!(question.multiple, body.multiple);
        let options: Vec<(String, Option<String>)> = question
            .suggestions
            .iter()
            .map(|s| (s.text.clone(), s.detail.clone()))
            .collect();
        let want: Vec<(String, Option<String>)> = body
            .suggestions
            .iter()
            .map(|o| (o.text.clone(), o.detail.clone()))
            .collect();
        assert_eq!(options, want);
        assert_eq!(question.edited_at.as_deref(), Some(T1));
        assert_eq!(question.edited_by.as_deref(), Some("agent"));
        assert_eq!(question.status, "open");
        assert_eq!(question.asked_by, None, "the asker stays the asker");
    }

    #[test]
    fn unchanged_options_keep_approvals_and_status() {
        let add = add_question(T0, 0, "q-qqqqqqq");
        let approve = q(
            Op::QuestionApprove {
                suggestion: 2,
                replace: false,
            },
            T1,
            0,
        );
        // Only the question line, context, recommended, default, blocking.
        let body = QuestionBody {
            text: "Which one, really?".into(),
            context: Some("More context.".into()),
            recommended: Some(1),
            default: Some(2),
            blocking: true,
            ..which()
        };
        let state = fold(&[add, approve.clone(), edit(body, T2, 0)]).unwrap();
        assert_eq!(approvals(&state), [false, true]);
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "answered");
        assert_eq!(question.last_decision, approve.eid, "no new decision");
    }

    #[test]
    fn changed_options_or_a_multiple_flip_clear_approvals() {
        let add = add_question(T0, 0, "q-qqqqqqq");
        let approve = q(
            Op::QuestionApprove {
                suggestion: 1,
                replace: false,
            },
            T1,
            0,
        );
        let renamed = QuestionBody::plain("Which?".into(), vec!["a2".into(), "b".into()]);
        let detailed = QuestionBody {
            suggestions: vec![
                OptionBody {
                    text: "a".into(),
                    detail: Some("now with detail".into()),
                },
                OptionBody {
                    text: "b".into(),
                    detail: None,
                },
            ],
            ..which()
        };
        let shorter = QuestionBody::plain("Which?".into(), vec!["a".into()]);
        let multiple = QuestionBody {
            multiple: true,
            ..which()
        };
        for body in [renamed, detailed, shorter, multiple] {
            let change = edit(body.clone(), T2, 0);
            let state = fold(&[add.clone(), approve.clone(), change.clone()]).unwrap();
            assert!(approvals(&state).iter().all(|a| !a), "{body:?}");
            let question = state.question("q-qqqqqqq").unwrap();
            assert_eq!(question.status, "open", "no free answer: open again");
            assert_eq!(question.last_decision, change.eid);
            assert_eq!(question.suggestions.len(), body.suggestions.len());
        }
        // With a free answer the question stays answered, its text kept.
        let answer = q(
            Op::QuestionAnswer {
                text: "free".into(),
            },
            T1,
            1,
        );
        let renamed = QuestionBody::plain("Which?".into(), vec!["x".into(), "y".into()]);
        let state = fold(&[add, approve, answer, edit(renamed, T2, 0)]).unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "answered");
        assert_eq!(question.answer_text.as_deref(), Some("free"));
        assert!(approvals(&state).iter().all(|a| !a));
    }

    #[test]
    fn an_edit_after_resolve_is_stale_and_a_later_resolve_needs_the_edit() {
        let add = add_question(T0, 0, "q-qqqqqqq");
        let approve = q(
            Op::QuestionApprove {
                suggestion: 1,
                replace: false,
            },
            T1,
            0,
        );
        let resolve = q(
            Op::QuestionResolve {
                basis: approve.eid.clone(),
            },
            T2,
            0,
        );
        let late = edit(
            QuestionBody::plain("Which?".into(), vec!["z".into()]),
            T3,
            0,
        );
        let state = fold(&[add.clone(), approve.clone(), resolve.clone(), late.clone()]).unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "resolved");
        assert_eq!(question.text, "Which?");
        assert_eq!(question.edited_at, None);
        assert_eq!(
            state.stale_edits,
            [("q-qqqqqqq".to_string(), late.eid.clone())]
        );
        // The other order: the edit (clearing the approval) sorts before
        // the resolve — the question is open again, so the resolve has
        // nothing to resolve (the fold's open rule: a no-op).
        let early = edit(
            QuestionBody::plain("Which?".into(), vec!["z".into()]),
            T1,
            1,
        );
        let state = fold(&[add, approve, early, resolve]).unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "open");
        assert_eq!(question.text, "Which?");
        assert_eq!(question.suggestions.len(), 1);
        assert!(state.stale_edits.is_empty());
    }

    #[test]
    fn edit_and_approve_from_two_clones_fold_the_same_in_any_order() {
        let add = add_question(T0, 0, "q-qqqqqqq");
        let approve = q(
            Op::QuestionApprove {
                suggestion: 1,
                replace: false,
            },
            T1,
            0,
        );
        let change = edit(
            QuestionBody::plain("Which?".into(), vec!["x".into(), "y".into()]),
            T1,
            1,
        );
        let one = fold(&[add.clone(), approve.clone(), change.clone()]).unwrap();
        let two = fold(&[change, approve, add]).unwrap();
        assert_eq!(one, two);
    }

    #[test]
    fn an_edit_on_an_unknown_question_waits() {
        let state = fold(&[edit(which(), T1, 0)]).unwrap();
        assert!(state.questions.is_empty());
        assert!(state.stale_edits.is_empty());
    }

    // --- clarify and decision changes (TCK-6cbv) -------------------------------------

    fn approve(n: i64, replace: bool, at: &str, k: i64) -> Event {
        q(
            Op::QuestionApprove {
                suggestion: n,
                replace,
            },
            at,
            k,
        )
    }

    /// A three-option question (`multiple` as given).
    fn add_three(multiple: bool) -> Event {
        Event::new(
            T0,
            0,
            "q-qqqqqqq",
            Some("agent".into()),
            Op::QuestionAdd {
                body: QuestionBody {
                    multiple,
                    ..QuestionBody::plain("Which?".into(), vec!["a".into(), "b".into(), "c".into()])
                },
                was: None,
            },
        )
    }

    #[test]
    fn new_ops_round_trip_as_v2_lines_with_their_keys() {
        let cases = [
            (
                Op::QuestionApprove {
                    suggestion: 2,
                    replace: true,
                },
                ",\"suggestion\":2,\"replace\":true}",
            ),
            (
                Op::QuestionApprove {
                    suggestion: 2,
                    replace: false,
                },
                ",\"suggestion\":2}",
            ),
            (
                Op::QuestionClarify {
                    note: Some("why\nthis?".into()),
                },
                ",\"note\":\"why\\nthis?\"}",
            ),
            (Op::QuestionClarify { note: None }, ",\"by\":\"Ada\"}"),
            (Op::QuestionUnclarify, ",\"by\":\"Ada\"}"),
            (
                Op::QuestionUnapprove {
                    suggestion: Some(3),
                },
                ",\"suggestion\":3}",
            ),
            (
                Op::QuestionUnapprove { suggestion: None },
                ",\"by\":\"Ada\"}",
            ),
            (Op::QuestionUnanswer, ",\"by\":\"Ada\"}"),
        ];
        for (op, tail) in cases {
            let event = Event::new(T1, 0, "q-qqqqqqq", Some("Ada".into()), op.clone());
            let line = event.line();
            assert!(line.starts_with("{\"v\":2,"), "{line}");
            assert!(
                line.contains(&format!("\"op\":\"{}\"", op.name())),
                "{line}"
            );
            assert!(line.trim_end().ends_with(tail), "{line} vs {tail}");
            let parsed = parse_line(line.trim_end()).unwrap();
            assert_eq!(parsed, event);
            assert_eq!(
                Event::new(T1, 0, "q-qqqqqqq", Some("Ada".into()), op).eid,
                event.eid,
                "stable eid"
            );
        }
    }

    #[test]
    fn new_op_keys_have_one_spelling() {
        let line = |op: Op| {
            Event::new(T1, 0, "q-qqqqqqq", None, op)
                .line()
                .trim_end()
                .to_string()
        };
        let approve = line(Op::QuestionApprove {
            suggestion: 1,
            replace: true,
        });
        // A tampered line fails the eid check after the key checks pass,
        // so assert on the key error itself.
        for (bad, needle) in [
            (
                approve.replacen("\"replace\":true", "\"replace\":false", 1),
                "\"replace\" must be true",
            ),
            (
                line(Op::QuestionClarify {
                    note: Some("x".into()),
                })
                .replacen("\"note\":\"x\"", "\"note\":\"\"", 1),
                "\"note\" is empty",
            ),
            (
                line(Op::QuestionUnapprove {
                    suggestion: Some(1),
                })
                .replacen("\"suggestion\":1", "\"suggestion\":0", 1),
                "1-based",
            ),
            (
                line(Op::QuestionUnanswer).replacen("}", ",\"text\":\"x\"}", 1),
                "unknown key \"text\"",
            ),
            (
                line(Op::QuestionUnclarify).replacen("}", ",\"note\":\"x\"}", 1),
                "unknown key \"note\"",
            ),
        ] {
            let err = parse_line(&bad).unwrap_err();
            assert!(err.contains(needle), "{bad}: {err}");
        }
    }

    #[test]
    fn replace_switches_and_additive_adds() {
        let single = fold(&[
            add_three(false),
            approve(1, true, T1, 0),
            approve(2, true, T2, 0),
        ])
        .unwrap();
        assert_eq!(approvals(&single), [false, true, false]);
        let multiple = fold(&[
            add_three(true),
            approve(1, false, T1, 0),
            approve(3, false, T2, 0),
        ])
        .unwrap();
        assert_eq!(approvals(&multiple), [true, false, true]);
    }

    #[test]
    fn a_legacy_log_with_two_v1_approvals_still_folds_to_two() {
        let add = Event::with_version(
            1,
            T0,
            0,
            "q-qqqqqqq",
            None,
            Op::QuestionAdd {
                body: QuestionBody::plain("Which?".into(), vec!["a".into(), "b".into()]),
                was: None,
            },
        );
        let one = Event::with_version(
            1,
            T1,
            0,
            "q-qqqqqqq",
            None,
            Op::QuestionApprove {
                suggestion: 1,
                replace: false,
            },
        );
        let two = Event::with_version(
            1,
            T2,
            0,
            "q-qqqqqqq",
            None,
            Op::QuestionApprove {
                suggestion: 2,
                replace: false,
            },
        );
        for event in [&one, &two] {
            let line = event.line();
            assert!(!line.contains("replace"), "{line}");
            assert_eq!(&parse_line(line.trim_end()).unwrap(), event);
        }
        let state = fold(&[add, one, two]).unwrap();
        assert_eq!(approvals(&state), [true, true]);
        assert_eq!(state.question("q-qqqqqqq").unwrap().status, "answered");
    }

    #[test]
    fn unapprove_one_or_all_recomputes_the_status() {
        let base = [
            add_three(true),
            approve(1, false, T1, 0),
            approve(3, false, T1, 1),
        ];
        let one = q(
            Op::QuestionUnapprove {
                suggestion: Some(1),
            },
            T2,
            0,
        );
        let mut events = base.to_vec();
        events.push(one.clone());
        let state = fold(&events).unwrap();
        assert_eq!(approvals(&state), [false, false, true]);
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "answered");
        assert_eq!(question.last_decision, one.eid);
        let all = q(Op::QuestionUnapprove { suggestion: None }, T3, 0);
        events.push(all.clone());
        let state = fold(&events).unwrap();
        assert_eq!(approvals(&state), [false, false, false]);
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "open");
        assert_eq!(question.answered_by, None);
        assert_eq!(question.last_decision, all.eid);
        // Nothing left to withdraw: a no-op, the decision unmoved.
        events.push(q(
            Op::QuestionUnapprove {
                suggestion: Some(3),
            },
            T3,
            1,
        ));
        assert_eq!(
            fold(&events)
                .unwrap()
                .question("q-qqqqqqq")
                .unwrap()
                .last_decision,
            all.eid
        );
    }

    #[test]
    fn unanswer_clears_the_answer_and_keeps_an_approval() {
        let answer = q(
            Op::QuestionAnswer {
                text: "free".into(),
            },
            T1,
            0,
        );
        let unanswer = q(Op::QuestionUnanswer, T2, 0);
        let state = fold(&[
            add_question(T0, 0, "q-qqqqqqq"),
            answer.clone(),
            unanswer.clone(),
        ])
        .unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "open");
        assert_eq!(question.answer_text, None);
        assert_eq!(question.answer_date, None);
        assert_eq!(question.last_decision, unanswer.eid);
        let state = fold(&[
            add_question(T0, 0, "q-qqqqqqq"),
            answer,
            approve(2, true, T1, 1),
            unanswer,
        ])
        .unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "answered");
        assert_eq!(approvals(&state), [false, true]);
    }

    #[test]
    fn a_resolve_after_a_change_holds_and_one_that_missed_it_is_stale() {
        let add = add_three(true);
        let one = approve(1, false, T1, 0);
        let three = approve(3, false, T1, 1);
        let unapprove = q(
            Op::QuestionUnapprove {
                suggestion: Some(1),
            },
            T2,
            0,
        );
        // Resolved after seeing the unapprove: it holds.
        let seen = q(
            Op::QuestionResolve {
                basis: unapprove.eid.clone(),
            },
            T3,
            0,
        );
        let state = fold(&[
            add.clone(),
            one.clone(),
            three.clone(),
            unapprove.clone(),
            seen,
        ])
        .unwrap();
        assert_eq!(state.question("q-qqqqqqq").unwrap().status, "resolved");
        assert!(state.stale_resolves.is_empty());
        // Another clone resolved on `three` and missed the unapprove,
        // which sorts before its resolve: stale.
        let missed = q(
            Op::QuestionResolve {
                basis: three.eid.clone(),
            },
            T3,
            0,
        );
        let state = fold(&[
            add.clone(),
            one.clone(),
            three.clone(),
            unapprove.clone(),
            missed.clone(),
        ])
        .unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "answered");
        assert_eq!(
            state.stale_resolves,
            [("q-qqqqqqq".to_string(), missed.eid.clone())]
        );
        // The other order: the resolve lands first, the unapprove is the
        // concurrent reversal — applied, `revised` stamped.
        let early = q(
            Op::QuestionResolve {
                basis: three.eid.clone(),
            },
            T1,
            2,
        );
        let state = fold(&[add, one, three, early, unapprove.clone()]).unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "answered");
        assert_eq!(question.revised_at.as_deref(), Some(T2));
        assert_eq!(approvals(&state), [false, false, true]);
    }

    #[test]
    fn clarify_flags_an_open_question_and_every_decision_or_edit_clears_it() {
        let add = add_question(T0, 0, "q-qqqqqqq");
        let flag = Event::new(
            T1,
            0,
            "q-qqqqqqq",
            Some("Ada".into()),
            Op::QuestionClarify {
                note: Some("why?".into()),
            },
        );
        let state = fold(&[add.clone(), flag.clone()]).unwrap();
        let question = state.question("q-qqqqqqq").unwrap();
        assert_eq!(question.status, "open");
        assert_eq!(question.last_decision, add.eid, "not a decision");
        assert_eq!(
            question.clarify,
            Some(FoldClarify {
                note: Some("why?".into()),
                by: Some("Ada".into()),
                at: T1.into(),
            })
        );
        // A second clarify replaces it.
        let again = q(Op::QuestionClarify { note: None }, T2, 0);
        let state = fold(&[add.clone(), flag.clone(), again]).unwrap();
        let clarify = state
            .question("q-qqqqqqq")
            .unwrap()
            .clarify
            .clone()
            .unwrap();
        assert_eq!((clarify.note, clarify.at.as_str()), (None, T2));
        for clear in [
            q(Op::QuestionUnclarify, T2, 0),
            q(Op::QuestionAnswer { text: "x".into() }, T2, 0),
            approve(1, true, T2, 0),
            edit(
                QuestionBody::plain("Which, given X?".into(), vec!["a".into(), "b".into()]),
                T2,
                0,
            ),
        ] {
            let state = fold(&[add.clone(), flag.clone(), clear.clone()]).unwrap();
            assert_eq!(
                state.question("q-qqqqqqq").unwrap().clarify,
                None,
                "{:?}",
                clear.op
            );
        }
        // On an answered question a clarify is a no-op.
        let state = fold(&[
            add,
            q(Op::QuestionAnswer { text: "x".into() }, T1, 1),
            q(Op::QuestionClarify { note: None }, T2, 0),
        ])
        .unwrap();
        assert_eq!(state.question("q-qqqqqqq").unwrap().clarify, None);
    }

    #[test]
    fn clarify_and_unapprove_from_two_clones_fold_the_same_in_any_order() {
        let events = [
            add_three(false),
            approve(2, true, T1, 0),
            q(Op::QuestionUnapprove { suggestion: None }, T2, 0),
            q(
                Op::QuestionClarify {
                    note: Some("?".into()),
                },
                T2,
                1,
            ),
            approve(3, true, T2, 2),
        ];
        let forward = fold(&events).unwrap();
        let mut reversed = events.to_vec();
        reversed.reverse();
        assert_eq!(forward, fold(&reversed).unwrap());
    }
}
