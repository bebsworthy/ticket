//! The discussion event log (TCK-0131, SPEC §4.2/§4.3/§5.2.1) — pure: the
//! `discussion.jsonl` line codec, the content-addressed event id, the
//! strict parser, the fold, and the backfill synthesis. No I/O, no SQL:
//! `store/discussion.rs` persists, `mirror/discussion.rs` reads and writes
//! the file.
//!
//! **One event per line**, a compact JSON object whose keys come in a fixed
//! order — `v, eid, at, n, op, id, by`, then the op's payload keys — and
//! that ends in `\n`. `eid` is the first 16 hex characters of sha256 over
//! the canonical line with `"eid":""`, so the id is content-addressed: a
//! union merge that keeps both sides' copy of one line collapses on it, a
//! backfill re-run reproduces it, and a mangled line fails verification.
//!
//! **Ordering** is `(at, n, eid)` — a hybrid logical clock: a writer stamps
//! `at = max(now, domain floor, newest at in the log)` and `n = 1 + max n`
//! among the log's events at that `at` (0 when none), so every event written
//! after seeing an event sorts after it. Concurrent events order by `eid`.
//!
//! **The fold** ([`fold`]) is a pure function of the event SET: replaying it
//! twice, or over a union-merged file with duplicated or shuffled lines,
//! gives the same state. Local verbs keep their strict CLI errors; only the
//! fold is lenient (the concurrent-reversal and stale-resolve rules below).
//!
//! **Versions** (TCK-97av, SPEC §5.2.1): this build writes every new line
//! as [`LOG_VERSION`] 2 and reads v1 and v2 (one key set, one op set). Each
//! event keeps the `v` it was written with — `v` is part of the eid
//! preimage, so a v1 line re-renders byte-identical with its original eid.
//! The backfill keeps writing v1 ([`BACKFILL_LOG_VERSION`]) so a re-run on
//! any clone reproduces the same lines.
//!
//! **Strictness**: a line with a higher `v` than this build knows, an
//! unknown key, an unknown op, a missing or mistyped field, a bad eid, or a
//! missing trailing newline makes the whole file a conflict — never a
//! silent drop. Git conflict-marker lines (a merge made without the
//! committed `merge=union` attribute) are skipped like `history.log`'s fold
//! does, so both sides' lines survive; the file is then rewritten clean.

use std::collections::{BTreeMap, HashMap, HashSet};

use sha2::{Digest, Sha256};

/// The event-format version this build writes; it reads `1..=LOG_VERSION`.
pub const LOG_VERSION: u64 = 2;

/// The version the backfill stamps (TCK-97av): its lines must reproduce
/// what every earlier release synthesized, eids included.
pub const BACKFILL_LOG_VERSION: u64 = 1;

/// The per-ticket log's file name inside `<ID>-<slug>/`.
pub const DISCUSSION_LOG: &str = "discussion.jsonl";

/// The shortest random suffix a comment/question id carries (`c-7k2m9xq`).
pub const MIN_DISCUSSION_SUFFIX: usize = 7;

/// One event of the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The event-format version the line was written with (part of the
    /// eid preimage, so never rewritten).
    pub v: u64,
    /// Content-addressed id (16 hex).
    pub eid: String,
    /// Canonical UTC timestamp.
    pub at: String,
    /// Tie-break counter among the ticket's events sharing `at`.
    pub n: i64,
    /// The comment (`c-…`) or question (`q-…`) the event acts on.
    pub id: String,
    /// The actor (TCK-0137): who wrote the event; `None` when unknown
    /// (every event before TCK-0137, the backfill). The fold records it on
    /// the entity (comment author, question asked/answered/resolved/revised
    /// by).
    pub by: Option<String>,
    pub op: Op,
}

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
        }
    }

    /// `true` for the comment ops (ids `c-…`), `false` for questions.
    pub fn is_comment(&self) -> bool {
        self.name().starts_with("comment.")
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
            Op::CommentEdit { text } | Op::QuestionAnswer { text } => {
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

impl Event {
    /// Build an event in this build's format ([`LOG_VERSION`]) and compute
    /// its eid.
    pub fn new(at: &str, n: i64, id: &str, by: Option<String>, op: Op) -> Event {
        Event::with_version(LOG_VERSION, at, n, id, by, op)
    }

    /// [`Event::new`] stamping an explicit format version (the backfill's
    /// v1, [`BACKFILL_LOG_VERSION`]).
    pub fn with_version(v: u64, at: &str, n: i64, id: &str, by: Option<String>, op: Op) -> Event {
        let mut event = Event {
            v,
            eid: String::new(),
            at: at.to_string(),
            n,
            id: id.to_string(),
            by,
            op,
        };
        event.eid = event.compute_eid();
        event
    }

    /// The canonical line (no trailing newline) with the given eid.
    fn canonical(&self, eid: &str) -> String {
        let by = match &self.by {
            Some(by) => json_string(by),
            None => "null".to_string(),
        };
        format!(
            "{{\"v\":{},\"eid\":{},\"at\":{},\"n\":{},\"op\":{},\"id\":{},\"by\":{by}{}}}",
            self.v,
            json_string(eid),
            json_string(&self.at),
            self.n,
            json_string(self.op.name()),
            json_string(&self.id),
            self.op.payload()
        )
    }

    /// sha256 over the canonical line with `"eid":""`, first 16 hex.
    pub fn compute_eid(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.canonical("").as_bytes());
        hasher
            .finalize()
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// The canonical line, `\n`-terminated — what the log stores.
    pub fn line(&self) -> String {
        let mut line = self.canonical(&self.eid);
        line.push('\n');
        line
    }

    /// The ordering key `(at, n, eid)`.
    pub fn key(&self) -> (&str, i64, &str) {
        (&self.at, self.n, &self.eid)
    }
}

/// JSON string literal (serde_json's escaping: `"`, `\`, and control
/// characters; everything else verbatim UTF-8).
fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// --- ids ----------------------------------------------------------------------------

/// The suffix length of a fresh comment/question id for a project holding
/// `count` comments + questions: TCK-0128's birthday rule, never below
/// [`MIN_DISCUSSION_SUFFIX`].
pub fn id_len(count: u64) -> usize {
    crate::ids::suffix_len(count + 1).max(MIN_DISCUSSION_SUFFIX)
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
    let mut seed = 0u32;
    loop {
        let mut hasher = Sha256::new();
        hasher.update(format!(
            "ticket-discussion-id-v1\0{prefix}\0{ticket}\0{legacy}\0{date}\0{text}\0{seed}"
        ));
        let stream = crate::ids::encode(&hasher.finalize());
        for end in len..=stream.len() {
            let suffix = &stream[..end];
            let id = format!("{prefix}-{suffix}");
            if crate::ids::is_hash_suffix(suffix) && !taken(&id) {
                return id;
            }
        }
        seed += 1;
    }
}

// --- parsing --------------------------------------------------------------------------

/// A parsed log file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedLog {
    /// Every event line, file order (duplicates kept).
    pub events: Vec<Event>,
    /// The bytes carry lines a clean rewrite would drop: conflict markers,
    /// blank lines, CR line ends.
    pub noncanonical: bool,
}

impl ParsedLog {
    /// The distinct eids of the file.
    pub fn eids(&self) -> HashSet<&str> {
        self.events.iter().map(|event| event.eid.as_str()).collect()
    }
}

/// Parse a whole `discussion.jsonl`. Errors name the 1-based line.
pub fn parse_log(bytes: &[u8]) -> Result<ParsedLog, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|err| format!("{DISCUSSION_LOG} is not valid UTF-8: {err}"))?;
    let mut parsed = ParsedLog::default();
    if text.is_empty() {
        return Ok(parsed);
    }
    if !text.ends_with('\n') {
        return Err(format!(
            "{DISCUSSION_LOG}: the last line has no trailing newline (a truncated write or a \
             hand edit) — every event line ends in \\n"
        ));
    }
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    if body.len() != text.len() {
        parsed.noncanonical = true;
    }
    for (index, raw) in body.split_terminator('\n').enumerate() {
        let number = index + 1;
        let line = match raw.strip_suffix('\r') {
            Some(line) => {
                parsed.noncanonical = true;
                line
            }
            None => raw,
        };
        if line.trim().is_empty() || is_conflict_marker(line) {
            parsed.noncanonical = true;
            continue;
        }
        let event =
            parse_line(line).map_err(|err| format!("{DISCUSSION_LOG} line {number}: {err}"))?;
        parsed.events.push(event);
    }
    Ok(parsed)
}

/// A git conflict-marker line: seven or more of `<`, `=`, `>` or `|`, then
/// the end of the line or a space and a label (the `history.log` rule).
fn is_conflict_marker(line: &str) -> bool {
    let Some(first) = line.chars().next() else {
        return false;
    };
    if !matches!(first, '<' | '=' | '>' | '|') {
        return false;
    }
    let run = line.chars().take_while(|c| *c == first).count();
    run >= 7 && {
        let rest = &line[run..];
        rest.is_empty() || rest.starts_with(' ')
    }
}

/// Parse and verify one line (no trailing newline).
pub fn parse_line(line: &str) -> Result<Event, String> {
    let value: serde_json::Value =
        serde_json::from_str(line).map_err(|err| format!("not a JSON object: {err}"))?;
    let serde_json::Value::Object(map) = value else {
        return Err("not a JSON object".to_string());
    };
    let version = match map.get("v") {
        Some(serde_json::Value::Number(number)) => number
            .as_u64()
            .ok_or_else(|| "\"v\" is not a version number".to_string())?,
        Some(_) => return Err("\"v\" is not a version number".to_string()),
        None => return Err("missing \"v\"".to_string()),
    };
    if version > LOG_VERSION {
        return Err(format!(
            "written by a newer ticket (event format v{version}; this build reads v{LOG_VERSION}) \
             — upgrade ticket"
        ));
    }
    if version == 0 {
        return Err(format!("unknown event format v{version}"));
    }
    let string = |key: &str| -> Result<String, String> {
        match map.get(key) {
            Some(serde_json::Value::String(text)) => Ok(text.clone()),
            Some(_) => Err(format!("\"{key}\" is not a string")),
            None => Err(format!("missing \"{key}\"")),
        }
    };
    let optional_string = |key: &str| -> Result<Option<String>, String> {
        match map.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(format!("\"{key}\" is not a string")),
        }
    };
    let eid = string("eid")?;
    if eid.len() != 16
        || !eid
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(format!(
            "\"eid\" {eid:?} is not 16 lowercase hex characters"
        ));
    }
    let at = string("at")?;
    if chrono::NaiveDateTime::parse_from_str(&at, crate::clock::TS_FORMAT).is_err()
        || at.len() != "2026-08-24T18:00:00Z".len()
    {
        return Err(format!(
            "\"at\" {at:?} is not a canonical timestamp (2026-08-24T18:00:00Z)"
        ));
    }
    let n = match map.get("n") {
        Some(serde_json::Value::Number(number)) => number
            .as_i64()
            .filter(|n| *n >= 0)
            .ok_or_else(|| "\"n\" is not a non-negative integer".to_string())?,
        Some(_) => return Err("\"n\" is not a non-negative integer".to_string()),
        None => return Err("missing \"n\"".to_string()),
    };
    let op_name = string("op")?;
    let id = string("id")?;
    let by = optional_string("by")?;
    let mut allowed: Vec<&str> = vec!["v", "eid", "at", "n", "op", "id", "by"];
    let op = match op_name.as_str() {
        "comment.add" => {
            allowed.extend(["target", "rev", "from", "to", "src", "text", "was"]);
            let target = string("target")?;
            if target != "desc" && target != "spec" {
                return Err(format!("\"target\" {target:?} must be desc or spec"));
            }
            let from = string("from")?;
            let to = string("to")?;
            for (key, anchor) in [("from", &from), ("to", &to)] {
                if crate::comments::Anchor::parse(anchor).is_err() {
                    return Err(format!(
                        "\"{key}\" {anchor:?} is not an L<line>-C<char> anchor"
                    ));
                }
            }
            Op::CommentAdd {
                target,
                rev: string("rev")?,
                from,
                to,
                src: string("src")?,
                text: string("text")?,
                was: optional_string("was")?,
            }
        }
        "comment.edit" => {
            allowed.push("text");
            Op::CommentEdit {
                text: string("text")?,
            }
        }
        "comment.close" => Op::CommentClose,
        "comment.reopen" => Op::CommentReopen,
        "comment.remove" => Op::CommentRemove,
        "question.add" => {
            allowed.extend([
                "text",
                "context",
                "suggestions",
                "recommended",
                "default",
                "blocking",
                "multiple",
                "was",
            ]);
            Op::QuestionAdd {
                body: parse_question_body(&map)?,
                was: optional_string("was")?,
            }
        }
        "question.answer" => {
            allowed.push("text");
            Op::QuestionAnswer {
                text: string("text")?,
            }
        }
        "question.approve" => {
            allowed.extend(["suggestion", "replace"]);
            let suggestion = match suggestion_number(&map)? {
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
            allowed.push("basis");
            Op::QuestionResolve {
                basis: string("basis")?,
            }
        }
        "question.reopen" => Op::QuestionReopen,
        "question.edit" => {
            allowed.extend([
                "text",
                "context",
                "suggestions",
                "recommended",
                "default",
                "blocking",
                "multiple",
            ]);
            Op::QuestionEdit {
                body: parse_question_body(&map)?,
            }
        }
        "question.clarify" => {
            allowed.push("note");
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
            allowed.push("suggestion");
            Op::QuestionUnapprove {
                suggestion: suggestion_number(&map)?,
            }
        }
        "question.unanswer" => Op::QuestionUnanswer,
        other => {
            return Err(format!(
                "unknown op {other:?} (written by a newer ticket? — upgrade ticket)"
            ))
        }
    };
    if let Some(key) = map.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!("unknown key {key:?} for op {op_name}"));
    }
    let shape_ok = (is_hash_id(&id) || is_legacy_id(&id))
        && id.starts_with(if op.is_comment() { "c-" } else { "q-" });
    if !shape_ok {
        return Err(format!(
            "\"id\" {id:?} is not a {} id",
            if op.is_comment() {
                "comment"
            } else {
                "question"
            }
        ));
    }
    let event = Event {
        v: version,
        eid: eid.clone(),
        at,
        n,
        id,
        by,
        op,
    };
    let expected = event.compute_eid();
    if expected != eid {
        return Err(format!(
            "eid {eid} does not match the line's content (expected {expected}) — a mangled line"
        ));
    }
    Ok(event)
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

/// Dedupe by eid and sort by `(at, n, eid)` — the fold order.
pub fn sort_dedupe(events: impl IntoIterator<Item = Event>) -> Vec<Event> {
    let mut by_eid: BTreeMap<String, Event> = BTreeMap::new();
    for event in events {
        by_eid.entry(event.eid.clone()).or_insert(event);
    }
    let mut out: Vec<Event> = by_eid.into_values().collect();
    out.sort_by(|a, b| a.key().cmp(&b.key()));
    out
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

fn collision(id: &str, first: &str, second: &str) -> String {
    format!(
        "id collision: {id} is added by two different events ({first} and {second}) — two \
         clones drew the same id; resolve with ticket sync --keep-db (the file's events are \
         archived to lost+found)"
    )
}

/// The hybrid-clock stamp of a new event: `at = max(now, floor, newest at)`
/// and `n` = 1 + the highest `n` at that `at` (0 when none).
pub fn next_stamp(events: &[(String, i64)], floor: &str, now: &str) -> (String, i64) {
    let newest = events.iter().map(|(at, _)| at.as_str()).max().unwrap_or("");
    let at = [now, floor, newest]
        .into_iter()
        .max()
        .unwrap_or(now)
        .to_string();
    let n = events
        .iter()
        .filter(|(event_at, _)| *event_at == at)
        .map(|(_, n)| n + 1)
        .max()
        .unwrap_or(0);
    (at, n)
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
    let mut n_at: HashMap<String, i64> = HashMap::new();
    for draft in drafts {
        let n = {
            let slot = n_at.entry(draft.at.clone()).or_insert(0);
            let n = *slot;
            *slot += 1;
            n
        };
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
        let newer = line.replacen("{\"v\":2", "{\"v\":3", 1);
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
        assert_eq!(id_len(1), 7);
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
        assert_eq!(fresh.v, LOG_VERSION);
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
        let three = line.replacen("{\"v\":2", "{\"v\":3", 1);
        let err = parse_line(&three).unwrap_err();
        assert!(
            err.contains("written by a newer ticket (event format v3; this build reads v2)"),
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
