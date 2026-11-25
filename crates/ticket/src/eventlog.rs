//! The event-log core (TCK-0131, generalized by TCK-5yyv, SPEC §5.2.1) —
//! pure: the JSONL line codec, the content-addressed event id, the strict
//! parser, the merge order and the hybrid-clock stamp, shared by the
//! per-ticket logs (`discussion.jsonl`, [`crate::discussion`];
//! `assets.jsonl`, [`crate::asset_log`]). Each log brings its ops
//! ([`LogOp`]) and its own fold. The project's one log of document comments
//! (`_docs/comments.jsonl`, [`crate::doc_comment_log`]) is on it too.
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
//! **Strictness**: a line with a higher `v` than this build knows, an
//! unknown key, an unknown op, a missing or mistyped field, a bad eid, or a
//! missing trailing newline makes the whole file a conflict — never a
//! silent drop. Git conflict-marker lines (a merge made without the
//! committed `merge=union` attribute) are skipped like `history.log`'s fold
//! does, so both sides' lines survive; the file is then rewritten clean.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Debug;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// The operations of one log.
pub trait LogOp: Clone + Debug + PartialEq + Eq + Sized {
    /// The log's file name: inside `<ID>-<slug>/`, or the folder of a
    /// project-wide log.
    const FILE: &'static str;

    /// The highest event-format version this build knows; it reads
    /// `1..=VERSION`.
    const VERSION: u64;

    /// The version a new line of this op is written at (TCK-s19b): the
    /// lowest that can hold it, so an older build refuses only the logs
    /// that use something it cannot read.
    fn min_version(&self) -> u64;

    /// The `op` key's value.
    fn name(&self) -> &'static str;

    /// The payload, rendered as `,"key":value` pairs in the fixed order.
    fn payload(&self) -> String;

    /// Parse the op `name` from the object of a line of format `version`:
    /// the op and the payload keys it allows.
    fn parse(
        version: u64,
        name: &str,
        map: &Map<String, Value>,
    ) -> Result<(Self, &'static [&'static str]), String>;

    /// Refuse an entity id this op cannot act on.
    fn check_id(&self, id: &str) -> Result<(), String>;
}

/// One event of a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event<O> {
    /// The event-format version the line was written with (part of the
    /// eid preimage, so never rewritten).
    pub v: u64,
    /// Content-addressed id (16 hex).
    pub eid: String,
    /// Canonical UTC timestamp.
    pub at: String,
    /// Tie-break counter among the ticket's events sharing `at`.
    pub n: i64,
    /// The entity the event acts on (`c-…`, `q-…`, `a-…`; a status entry,
    /// `<status>@<time>`).
    pub id: String,
    /// The actor (TCK-0137): who wrote the event; `None` when unknown.
    pub by: Option<String>,
    pub op: O,
}

impl<O: LogOp> Event<O> {
    /// Build an event at its op's version ([`LogOp::min_version`]) and
    /// compute its eid.
    pub fn new(at: &str, n: i64, id: &str, by: Option<String>, op: O) -> Event<O> {
        Event::with_version(op.min_version(), at, n, id, by, op)
    }

    /// [`Event::new`] stamping an explicit format version.
    pub fn with_version(v: u64, at: &str, n: i64, id: &str, by: Option<String>, op: O) -> Event<O> {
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
        format!(
            "{{\"v\":{},\"eid\":{},\"at\":{},\"n\":{},\"op\":{},\"id\":{},\"by\":{}{}}}",
            self.v,
            json_string(eid),
            json_string(&self.at),
            self.n,
            json_string(self.op.name()),
            json_string(&self.id),
            json_optional(self.by.as_deref()),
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
pub(crate) fn json_string(value: &str) -> String {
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

/// [`json_string`], or `null`.
pub(crate) fn json_optional(value: Option<&str>) -> String {
    match value {
        Some(value) => json_string(value),
        None => "null".to_string(),
    }
}

// --- ids ----------------------------------------------------------------------------

/// A content-derived entity id: `<prefix>-` + base32(sha256(`preimage` +
/// `\0` + seed)), `len` characters, extended one at a time while the
/// suffix is all digits or already `taken` — deterministic, so a re-run
/// agrees.
pub(crate) fn derive_id(
    prefix: &str,
    preimage: &str,
    len: usize,
    taken: &dyn Fn(&str) -> bool,
) -> String {
    let mut seed = 0u32;
    loop {
        let mut hasher = Sha256::new();
        hasher.update(format!("{preimage}\0{seed}"));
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLog<O> {
    /// Every event line, file order (duplicates kept).
    pub events: Vec<Event<O>>,
    /// The bytes carry lines a clean rewrite would drop: conflict markers,
    /// blank lines, CR line ends.
    pub noncanonical: bool,
}

impl<O> Default for ParsedLog<O> {
    fn default() -> Self {
        ParsedLog {
            events: Vec::new(),
            noncanonical: false,
        }
    }
}

impl<O> ParsedLog<O> {
    /// The distinct eids of the file.
    pub fn eids(&self) -> HashSet<&str> {
        self.events.iter().map(|event| event.eid.as_str()).collect()
    }
}

/// Parse a whole log file. Errors name the 1-based line.
pub fn parse_log<O: LogOp>(bytes: &[u8]) -> Result<ParsedLog<O>, String> {
    let file = O::FILE;
    let text =
        std::str::from_utf8(bytes).map_err(|err| format!("{file} is not valid UTF-8: {err}"))?;
    let mut parsed = ParsedLog::default();
    if text.is_empty() {
        return Ok(parsed);
    }
    if !text.ends_with('\n') {
        return Err(format!(
            "{file}: the last line has no trailing newline (a truncated write or a \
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
        let event = parse_line(line).map_err(|err| format!("{file} line {number}: {err}"))?;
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

/// A required string field.
pub(crate) fn string_field(map: &Map<String, Value>, key: &str) -> Result<String, String> {
    match map.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        Some(_) => Err(format!("\"{key}\" is not a string")),
        None => Err(format!("missing \"{key}\"")),
    }
}

/// An optional string field (absent and `null` are `None`).
pub(crate) fn optional_string_field(
    map: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("\"{key}\" is not a string")),
    }
}

/// A required integer field, 0 or more.
pub(crate) fn count_field(map: &Map<String, Value>, key: &str) -> Result<i64, String> {
    match map.get(key) {
        Some(Value::Number(number)) => number
            .as_i64()
            .filter(|n| *n >= 0)
            .ok_or_else(|| format!("\"{key}\" is not a non-negative integer")),
        Some(_) => Err(format!("\"{key}\" is not a non-negative integer")),
        None => Err(format!("missing \"{key}\"")),
    }
}

/// Parse and verify one line (no trailing newline).
pub fn parse_line<O: LogOp>(line: &str) -> Result<Event<O>, String> {
    let value: Value =
        serde_json::from_str(line).map_err(|err| format!("not a JSON object: {err}"))?;
    let Value::Object(map) = value else {
        return Err("not a JSON object".to_string());
    };
    let version = match map.get("v") {
        Some(Value::Number(number)) => number
            .as_u64()
            .ok_or_else(|| "\"v\" is not a version number".to_string())?,
        Some(_) => return Err("\"v\" is not a version number".to_string()),
        None => return Err("missing \"v\"".to_string()),
    };
    if version > O::VERSION {
        return Err(format!(
            "written by a newer ticket (event format v{version}; this build reads v{}) \
             — upgrade ticket",
            O::VERSION
        ));
    }
    if version == 0 {
        return Err(format!("unknown event format v{version}"));
    }
    let eid = string_field(&map, "eid")?;
    if eid.len() != 16
        || !eid
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(format!(
            "\"eid\" {eid:?} is not 16 lowercase hex characters"
        ));
    }
    let at = string_field(&map, "at")?;
    if !is_canonical_time(&at) {
        return Err(format!(
            "\"at\" {at:?} is not a canonical timestamp (2026-08-24T18:00:00Z)"
        ));
    }
    let n = count_field(&map, "n")?;
    let op_name = string_field(&map, "op")?;
    let id = string_field(&map, "id")?;
    let by = optional_string_field(&map, "by")?;
    let (op, allowed) = O::parse(version, &op_name, &map)?;
    const ENVELOPE: [&str; 7] = ["v", "eid", "at", "n", "op", "id", "by"];
    if let Some(key) = map
        .keys()
        .find(|key| !ENVELOPE.contains(&key.as_str()) && !allowed.contains(&key.as_str()))
    {
        return Err(format!("unknown key {key:?} for op {op_name}"));
    }
    op.check_id(&id)?;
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

/// `2026-08-24T18:00:00Z`, exactly.
pub(crate) fn is_canonical_time(at: &str) -> bool {
    at.len() == "2026-08-24T18:00:00Z".len()
        && chrono::NaiveDateTime::parse_from_str(at, crate::clock::TS_FORMAT).is_ok()
}

/// The [`LogOp::parse`] error of an op this build does not know.
pub(crate) fn unknown_op(name: &str) -> String {
    format!("unknown op {name:?} (written by a newer ticket? — upgrade ticket)")
}

/// Dedupe by eid and sort by `(at, n, eid)` — the fold order.
pub fn sort_dedupe<O: LogOp>(events: impl IntoIterator<Item = Event<O>>) -> Vec<Event<O>> {
    let mut by_eid: BTreeMap<String, Event<O>> = BTreeMap::new();
    for event in events {
        by_eid.entry(event.eid.clone()).or_insert(event);
    }
    let mut out: Vec<Event<O>> = by_eid.into_values().collect();
    out.sort_by(|a, b| a.key().cmp(&b.key()));
    out
}

/// A log file without the lines a clean rewrite drops (markers, blank lines,
/// CRs, duplicates): its own events, first occurrence order — and their eids.
pub(crate) fn own_lines<O: LogOp>(
    parsed: &ParsedLog<O>,
    bytes: &[u8],
) -> (Vec<u8>, HashSet<String>) {
    if !parsed.noncanonical {
        let seen = parsed.events.iter().map(|e| e.eid.clone()).collect();
        return (bytes.to_vec(), seen);
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for event in &parsed.events {
        if seen.insert(event.eid.clone()) {
            out.extend_from_slice(event.line().as_bytes());
        }
    }
    (out, seen)
}

/// The whole log rendered from events (one line each, in their order).
pub fn render_log<O: LogOp>(events: &[Event<O>]) -> String {
    events.iter().map(Event::line).collect()
}

/// The fold error of one id added by two different events.
pub(crate) fn collision(id: &str, first: &str, second: &str) -> String {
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

/// Hand out consecutive `n` per `at` to planned events already in order —
/// the backfills' stamping.
#[derive(Debug, Default)]
pub(crate) struct Sequencer(BTreeMap<String, i64>);

impl Sequencer {
    pub(crate) fn next(&mut self, at: &str) -> i64 {
        let slot = self.0.entry(at.to_string()).or_insert(0);
        let n = *slot;
        *slot += 1;
        n
    }
}
