//! Typed entities (SPEC §4): one struct per database table row, with field
//! names matching the schema v1 columns so the mapping is mechanical.
//!
//! Every struct derives [`Serialize`] for the later `--json` payloads
//! (TCK-0009+ render their exact shapes; comments serialize their anchors as
//! `from_lc`/`to_lc` here — the SPEC §4.2 `from`/`to` JSON view is a
//! rendering concern, not a storage one).
//!
//! Enum-like text columns (`status`, `target`) stay `String`: their value
//! sets are enforced by the schema v1 CHECK constraints, and lifecycle
//! behavior lands with TCK-0004+.

use serde::Serialize;

use crate::skeleton::is_skeleton;

/// The six ticket statuses (SPEC §4.1). Open/Closed group membership per
/// SPEC §3: `idea|backlog|todo|doing` = Open, `done|canceled` = Closed.
/// Lifecycle semantics (TCK-0004): transitions are free-form; entering a
/// Closed status sets `closed_at`, any transition out clears it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TicketStatus {
    Idea,
    Backlog,
    Todo,
    Doing,
    Done,
    Canceled,
}

impl TicketStatus {
    /// Every status, in SPEC §4.1 order.
    pub const ALL: [TicketStatus; 6] = [
        TicketStatus::Idea,
        TicketStatus::Backlog,
        TicketStatus::Todo,
        TicketStatus::Doing,
        TicketStatus::Done,
        TicketStatus::Canceled,
    ];

    /// The `|`-joined name list used in error messages and help text.
    pub const NAMES: &str = "idea|backlog|todo|doing|done|canceled";

    /// The canonical wire/storage spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            TicketStatus::Idea => "idea",
            TicketStatus::Backlog => "backlog",
            TicketStatus::Todo => "todo",
            TicketStatus::Doing => "doing",
            TicketStatus::Done => "done",
            TicketStatus::Canceled => "canceled",
        }
    }

    /// Parse one status name (case-sensitive; the schema CHECK is too).
    pub fn parse(s: &str) -> Option<TicketStatus> {
        TicketStatus::ALL.into_iter().find(|st| st.as_str() == s)
    }

    /// Open/Closed grouping (SPEC §3).
    pub fn is_closed(self) -> bool {
        matches!(self, TicketStatus::Done | TicketStatus::Canceled)
    }
}

/// A ticket row (SPEC §4.1 / schema v1 `tickets`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ticket {
    /// `<SHORTCODE>-<suffix>`, e.g. `TCK-k3v9` (TCK-0128 hash id; a
    /// never-migrated legacy database may still hold `TCK-0042`).
    pub id: String,
    /// The legacy id this ticket was migrated from (TCK-0128
    /// `ticket_aliases`), e.g. `TCK-0042`; `None` for tickets born with a
    /// hash id. Mirrored as `was:`, never revision-covered.
    pub was: Option<String>,
    /// Local insertion sequence (TCK-0128: demoted from the id's number —
    /// per clone, never parsed from or into an id; only the board-rank
    /// seed still reads it).
    pub num: i64,
    pub title: String,
    /// `idea` | `backlog` | `todo` | `doing` | `done` | `canceled`.
    pub status: String,
    /// Slug into the theme registry, or `None`.
    pub theme: Option<String>,
    /// Target application release, or `None`.
    pub release: Option<i64>,
    /// Per-column board order key (TCK-0080) — meaningful only within the
    /// ticket's current open status; lexicographic order of the strings is
    /// the column order. `None` for closed/unordered rows (columns sort by
    /// `closed_at`/`num` there). Never mirrored, never revision-covered:
    /// ordering is workflow state, not content.
    pub card_rank: Option<String>,
    /// Canonical UTC timestamp ([`crate::clock`]).
    pub created_at: String,
    pub modified_at: String,
    /// Set when entering a Closed status; cleared on reopen.
    pub closed_at: Option<String>,
    /// When the ticket entered its current status (TCK-0108): stamped by
    /// every status change (creation included), untouched by same-status
    /// writes. Mirrored (`status_changed:`) and revision-covered.
    pub status_changed_at: String,
    /// Every status the ticket entered, oldest first (TCK-0118): one entry
    /// per status change (creation included), the last entry always
    /// `(status, status_changed_at)`. Empty = a legacy ticket whose changes
    /// predate the field (nothing recorded yet). Mirrored (`history:`) and
    /// revision-covered.
    pub status_history: Vec<StatusEntry>,
    /// Content hash of `description` ([`crate::hashes::doc_hash`], TCK-0005).
    pub desc_hash: String,
    /// Content hash of `spec` ([`crate::hashes::doc_hash`]).
    pub spec_hash: String,
    /// Content hash of `report` ([`crate::hashes::doc_hash`], TCK-z7vr).
    pub report_hash: String,
    /// Composite revision hash ([`crate::hashes::revision`], TCK-0005).
    pub revision: String,
    /// Who holds the ticket (TCK-0137): set by `claim` (with `doing`, in
    /// one guarded UPDATE) or `update`'s `assignee` key, cleared by
    /// `unclaim`. Validated like an actor ([`crate::actor::validate`]).
    /// Mirrored (`assignee:`, omitted when `None`) and revision-covered
    /// only when `Some` (unassigned tickets keep their revisions).
    pub assignee: Option<String>,
    /// Since when the assignee holds the ticket (TCK-6whs). Database-only,
    /// like the lease: never mirrored, never revision-covered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claimed_at: Option<String>,
    /// The time limit on the claim, if it has one (TCK-6whs). Only a ticket
    /// in `doing` with an assignee has a lease.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lease: Option<Lease>,
    pub description: String,
    pub spec: String,
    /// The implementation report (TCK-z7vr): what came out and which
    /// decisions were made on the way. Revision-covered only when non-empty
    /// (a ticket without one keeps its revision).
    pub report: String,
    /// Soft-delete tombstone.
    pub deleted_at: Option<String>,
}

impl Ticket {
    /// In `todo` with a spec nobody has written (TCK-ma7j): blank or a
    /// skeleton (TCK-e97g). Flagged, never refused, and not a readiness
    /// reason.
    pub fn todo_without_spec(&self) -> bool {
        self.status == TicketStatus::Todo.as_str() && is_skeleton(&self.spec)
    }
}

/// The time limit on a claim (TCK-6whs, SPEC §4.1 "Leases").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Lease {
    /// How long it runs, in seconds; what a heartbeat renews it by.
    pub ttl: i64,
    /// Canonical UTC timestamp: from then on the claim can be taken.
    pub expires_at: String,
}

impl Lease {
    pub fn expired(&self) -> bool {
        self.expires_at <= crate::clock::now_utc()
    }
}

/// One status-history entry (TCK-0118): the ticket entered `status` at
/// `at` (canonical UTC). The previous status is the previous entry.
/// TCK-0137: `actor` is who made the move (`None` when unknown — every
/// entry written before TCK-0137, imports, an unresolvable identity).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusEntry {
    pub status: String,
    pub at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

impl StatusEntry {
    /// An entry without an actor.
    pub fn new(status: &str, at: &str) -> StatusEntry {
        StatusEntry {
            status: status.to_string(),
            at: at.to_string(),
            actor: None,
        }
    }

    /// The canonical token — the `history.log` line and the storage
    /// column's unit (space-separated there): `status@at`, or (TCK-0137)
    /// `status@at@<actor>` with the actor percent-encoded
    /// ([`encode_actor`]) so the token stays space- and `@`-free. An entry
    /// without an actor keeps its exact pre-TCK-0137 bytes.
    pub fn token(&self) -> String {
        match &self.actor {
            Some(actor) => format!("{}@{}@{}", self.status, self.at, encode_actor(actor)),
            None => format!("{}@{}", self.status, self.at),
        }
    }

    /// Parse one token; shape only (the status and timestamp are validated
    /// by the callers that need it). `None` on no `@`. The actor slot is
    /// everything after the second `@`, percent-decoded; an empty or
    /// undecodable slot reads as no actor.
    pub fn parse_token(token: &str) -> Option<StatusEntry> {
        let mut parts = token.trim().splitn(3, '@');
        let status = parts.next()?;
        let at = parts.next()?;
        let actor = parts.next().and_then(decode_actor);
        (!status.is_empty() && !at.is_empty()).then(|| StatusEntry {
            status: status.to_string(),
            at: at.to_string(),
            actor,
        })
    }
}

/// Percent-encode an actor for a status-history token (TCK-0137): `%`,
/// space, `@` and every control character become `%XX` (UTF-8 bytes), so
/// the token never splits on whitespace or the `@` separators. Everything
/// else passes through.
pub fn encode_actor(actor: &str) -> String {
    let mut out = String::with_capacity(actor.len());
    for ch in actor.chars() {
        if ch == '%' || ch == '@' || ch.is_whitespace() || ch.is_control() {
            let mut buf = [0u8; 4];
            for byte in ch.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Invert [`encode_actor`]; `None` for an empty slot or a malformed escape
/// (a hand edit — the entry keeps its status and stamp, just no actor).
pub fn decode_actor(slot: &str) -> Option<String> {
    if slot.is_empty() {
        return None;
    }
    let bytes = slot.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = slot.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok().filter(|text| !text.is_empty())
}

/// Fold a raw status history into its canonical form (TCK-0130, SPEC
/// §5.2.1 "`history.log` on import") — the one shared reading of
/// `history.log`, the legacy `history:` block and their concatenation, so
/// the database always holds the folded form. `raw` is one
/// `status@timestamp` token per line (the TCK-0137 `status@at@actor`
/// form is accepted, its actor ignored); `status` is the file's
/// `status:` line, consulted only for the final-tie rule:
///
/// 1. newlines canonicalized (CRLF, lone CR) and a leading BOM stripped;
/// 2. blank lines and git conflict-marker lines (`<<<<<<<`, `|||||||`,
///    `=======`, `>>>>>>>`) skipped — a plain merge without the union
///    attribute leaves markers around two appends, and skipping them
///    yields the union (a diff3 base section only repeats entries);
/// 3. every remaining trimmed line must be a token with a known status
///    and a canonical timestamp — any invalid line fails the whole fold
///    (the caller turns it into a conflict, file preserved);
/// 4. stable sort by timestamp (a union is ours-then-theirs, so disorder
///    is normal); ties keep file order, except that in the final run of
///    equal timestamps an entry naming `status` sorts last;
/// 5. exact duplicates (same status and timestamp) dropped anywhere — the
///    first copy wins, taking a later copy's actor when it has none;
/// 6. consecutive same-status entries collapsed, keeping the earliest
///    (SPEC §4.1: a same-status write records nothing).
///
/// The last-entry-names-`status:` rule (step 7) is the caller's: an
/// unchanged history never needs it (a status-only edit appends).
pub fn fold_status_history(raw: &str, status: &str) -> Result<Vec<StatusEntry>, String> {
    Ok(fold_history_entries(parse_history_lines(raw)?, status))
}

/// Steps 1–3 of [`fold_status_history`]: every entry of `raw`, in file
/// order, nothing folded.
pub(crate) fn parse_history_lines(raw: &str) -> Result<Vec<StatusEntry>, String> {
    let unified = raw.replace("\r\n", "\n").replace('\r', "\n");
    let text = unified.strip_prefix('\u{feff}').unwrap_or(&unified);
    let mut entries: Vec<StatusEntry> = Vec::new();
    for line in text.lines() {
        let item = line.trim();
        if item.is_empty() || is_conflict_marker(item) {
            continue;
        }
        let mut parts = item.splitn(3, '@');
        let (Some(state), Some(at)) = (parts.next(), parts.next()) else {
            return Err(format!(
                "history entry {item:?} is not a status@timestamp token (e.g. \
                 todo@2026-08-24T18:00:00Z)"
            ));
        };
        if state.is_empty() || at.is_empty() {
            return Err(format!(
                "history entry {item:?} is not a status@timestamp token (e.g. \
                 todo@2026-08-24T18:00:00Z)"
            ));
        }
        if TicketStatus::parse(state).is_none() {
            return Err(format!(
                "history entry {item:?}: invalid status {state:?}: must be one of {}",
                TicketStatus::NAMES
            ));
        }
        if chrono::NaiveDateTime::parse_from_str(at, crate::clock::TS_FORMAT).is_err() {
            return Err(format!(
                "history entry {item:?}: timestamp is not in the canonical format \
                 2026-08-24T18:00:00Z"
            ));
        }
        entries.push(StatusEntry {
            status: state.to_string(),
            at: at.to_string(),
            actor: parts.next().and_then(decode_actor),
        });
    }
    Ok(entries)
}

/// Steps 4–6 of [`fold_status_history`].
pub(crate) fn fold_history_entries(
    mut entries: Vec<StatusEntry>,
    status: &str,
) -> Vec<StatusEntry> {
    // 4. Stable sort; canonical timestamps compare as strings.
    entries.sort_by(|a, b| a.at.cmp(&b.at));
    if let Some(last_at) = entries.last().map(|entry| entry.at.clone()) {
        let start = entries
            .iter()
            .position(|entry| entry.at == last_at)
            .unwrap_or(entries.len());
        let tail: Vec<StatusEntry> = entries.split_off(start);
        let (named, others): (Vec<StatusEntry>, Vec<StatusEntry>) =
            tail.into_iter().partition(|entry| entry.status == status);
        entries.extend(others);
        entries.extend(named);
    }
    // 5. Exact duplicates anywhere (an actor-less copy adopts the actor of
    // a later one: the same move, recorded by a newer writer).
    let mut first: std::collections::HashMap<(String, String), usize> =
        std::collections::HashMap::new();
    let mut kept: Vec<StatusEntry> = Vec::with_capacity(entries.len());
    for entry in entries {
        let key = (entry.status.clone(), entry.at.clone());
        match first.get(&key) {
            Some(&index) => {
                if kept[index].actor.is_none() {
                    kept[index].actor = entry.actor;
                }
            }
            None => {
                first.insert(key, kept.len());
                kept.push(entry);
            }
        }
    }
    let mut entries = kept;
    // 6. Consecutive repeats keep the earliest.
    entries.dedup_by(|later, earlier| later.status == earlier.status);
    entries
}

/// A git conflict-marker line (`<<<<<<< ours`, `||||||| base`, `=======`,
/// `>>>>>>> theirs`) — seven marker characters, alone or before a space.
fn is_conflict_marker(line: &str) -> bool {
    ["<<<<<<<", "|||||||", "=======", ">>>>>>>"]
        .iter()
        .any(|marker| {
            line.strip_prefix(marker)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
}

/// The storage encoding of a status history: space-separated tokens,
/// `None` (SQL NULL) when empty.
pub fn encode_status_history(history: &[StatusEntry]) -> Option<String> {
    (!history.is_empty()).then(|| {
        history
            .iter()
            .map(StatusEntry::token)
            .collect::<Vec<_>>()
            .join(" ")
    })
}

/// Decode [`encode_status_history`]'s column; malformed tokens (only a
/// hand-edited database can hold them) are skipped.
pub fn decode_status_history(column: Option<&str>) -> Vec<StatusEntry> {
    column
        .map(|text| {
            text.split_whitespace()
                .filter_map(StatusEntry::parse_token)
                .collect()
        })
        .unwrap_or_default()
}

/// A theme row (SPEC §4.5 / schema v1 `themes`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Theme {
    pub slug: String,
    pub name: String,
    pub description: Option<String>,
    pub color: Option<String>,
}

/// A comment row (SPEC §4.2 / schema v1 `comments`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Comment {
    /// `c-7k2m9xq` (TCK-0131: random; legacy `c-000123` is an alias).
    pub id: String,
    /// Owning ticket id.
    pub ticket: String,
    pub date: String,
    /// `desc` | `spec` | `report`.
    pub target: String,
    /// `desc_hash`/`spec_hash`/`report_hash` of the document at comment time.
    pub target_revision: String,
    /// Anchor start, `L3-C1` (SPEC §4.2 `from`).
    pub from_lc: String,
    /// Anchor end, `L6-C270` (SPEC §4.2 `to`).
    pub to_lc: String,
    /// Quoted anchor text used for re-anchoring (TCK-0014).
    pub src_text: String,
    pub text: String,
    /// `open` | `closed`.
    pub status: String,
    /// Re-anchoring failed; still readable, never an error (SPEC §4.2).
    pub drifted: bool,
    pub deleted_at: Option<String>,
    /// TCK-0137: who added it (the `comment.add` event's `by`); `None`
    /// when unknown.
    pub actor: Option<String>,
}

/// A question row (SPEC §4.3 / schema v1 `questions`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Question {
    /// `q-7k2m9xq` (TCK-0131: random; legacy `q-000045` is an alias).
    pub id: String,
    /// Owning ticket id.
    pub ticket: String,
    pub date: String,
    /// `open` | `answered` | `resolved`.
    pub status: String,
    pub question: String,
    pub answer_date: Option<String>,
    pub answer_text: Option<String>,
    /// When the question was last reopened (TCK-0106) — the decision was
    /// revised after it was resolved. `None` until the first reopen.
    pub revised_at: Option<String>,
    /// TCK-0131: the legacy sequential id (`q-000045`) a backfilled
    /// question carried — `discussion_aliases`; `None` for new questions.
    pub was: Option<String>,
    /// TCK-0137 actors, the fold of the events' `by` (`None` = unknown):
    /// who asked, who last answered or approved, who resolved, who
    /// reopened.
    pub asked_by: Option<String>,
    pub answered_by: Option<String>,
    pub resolved_by: Option<String>,
    pub revised_by: Option<String>,
    /// TCK-97av (schema 19): why it is asked (markdown), the recommended
    /// and the default option (1-based; the default is what the agent does
    /// if nobody answers), and the blocking / multiple-choice flags.
    pub context: Option<String>,
    pub recommended_option: Option<i64>,
    pub default_option: Option<i64>,
    pub blocking: bool,
    pub multiple: bool,
    /// TCK-sydn (schema 20): when the question was last edited in place
    /// (`question edit`) and by whom; `None` until the first edit.
    pub edited_at: Option<String>,
    pub edited_by: Option<String>,
    /// TCK-6cbv (schema 21): the clarify flag — when the human asked the
    /// agent for more context, the optional note, and who asked; all
    /// `None` while no request stands (`clarify_at` is the flag).
    pub clarify_at: Option<String>,
    pub clarify_note: Option<String>,
    pub clarify_by: Option<String>,
    /// TCK-y72z: when the standing decision was last changed — the `at` of
    /// the latest `question.answer`/`approve`/`unapprove`/`unanswer` event
    /// while the status is `answered` or `resolved`; `None` while `open`.
    /// Derived on read (`store::questions::DECIDED_AT_SQL`), no column.
    pub decided_at: Option<String>,
}

/// A suggestion row attached to a question (SPEC §4.3 / schema v1
/// `suggestions`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    /// Parent question id.
    pub question: String,
    /// Position within the question's suggestion list.
    pub idx: i64,
    pub text: String,
    /// TCK-97av: the option's free-markdown detail.
    pub detail: Option<String>,
    pub approved: bool,
}

/// One `blocks` edge (SPEC §4.4): `blocker` blocks `blocked`. The inverse
/// `blocked_by` is derived on read, never stored twice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlockLink {
    pub blocker: String,
    pub blocked: String,
}

/// One `related` edge (SPEC §4.4): symmetric, normalized so `a < b`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelatedLink {
    pub a: String,
    pub b: String,
}

/// An asset row (TCK-0086, SPEC §4.6 / schema v6 `assets`): media attached
/// to a ticket. File-authoritative by design — the bytes live ONLY in the
/// mirror file `<task_dir>/<ID>-<slug>/assets/<filename>` (committed to
/// git); the row is metadata, with `sha256` the integrity anchor that lets
/// the sync engine verify/import bytes without the database holding a copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Asset {
    /// `a-7k2m9xq` — the same on every clone (TCK-5yyv).
    pub id: String,
    /// Owning ticket id.
    pub ticket: String,
    /// Sanitized on-disk name (basename, control chars stripped, ≤
    /// [`crate::consts::ASSET_FILENAME_MAX_BYTES`] bytes) — unique among the
    /// ticket's live assets, and the last path segment of the mirror file.
    pub filename: String,
    /// Detected at add/import time from the bytes and the filename
    /// ([`crate::assets::detect_mime`], TCK-4wqq): one canonical mime per
    /// [`AssetKind`], never a client-claimed type header. The stored truth
    /// `kind` derives from.
    pub mime: String,
    /// Derived from `mime` by the row mapper ([`AssetKind::from_mime`]) —
    /// never stored.
    pub kind: AssetKind,
    /// Byte size of the mirror file.
    pub size: i64,
    /// Full 64-hex sha256 of the file bytes ([`crate::hashes::file_hash`]).
    pub sha256: String,
    /// Optional alt/caption text (searchable, and the reference's label).
    pub caption: Option<String>,
    /// The in-document markdown reference ([`crate::assets::asset_reference`]):
    /// `![label](assets/<file>)` for images and SVG, `[label](assets/<file>)`
    /// otherwise. Computed by the row mapper — never stored.
    pub reference: String,
    /// 1 + how often the bytes were replaced (TCK-5yyv).
    pub version: i64,
    /// Names the asset had before, oldest first; never the current one.
    /// Empty in the whole-project reads.
    pub former_names: Vec<String>,
    /// Canonical UTC timestamp of the add.
    pub created_at: String,
    /// When the asset last changed (bytes, name, caption, removal); the
    /// add's stamp when never.
    pub updated_at: String,
    /// Soft-delete tombstone (`asset remove`).
    pub deleted_at: Option<String>,
}

/// What kind of thing an asset is (TCK-4wqq, SPEC §4.6), derived from its
/// stored mime. The serde names are a wire contract:
/// `image svg html markdown mermaid json pdf text other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetKind {
    Image,
    Svg,
    Html,
    Markdown,
    Mermaid,
    Json,
    Pdf,
    Text,
    Other,
}

impl AssetKind {
    /// Total: an unknown mime (one a newer binary wrote, say) is `Other`.
    pub fn from_mime(mime: &str) -> AssetKind {
        match mime {
            "image/png" | "image/jpeg" | "image/gif" | "image/webp" => AssetKind::Image,
            "image/svg+xml" => AssetKind::Svg,
            "text/html" => AssetKind::Html,
            "text/markdown" => AssetKind::Markdown,
            "text/vnd.mermaid" => AssetKind::Mermaid,
            "application/json" => AssetKind::Json,
            "application/pdf" => AssetKind::Pdf,
            "text/plain" => AssetKind::Text,
            _ => AssetKind::Other,
        }
    }

    /// The wire name (the serde spelling).
    pub fn as_str(self) -> &'static str {
        match self {
            AssetKind::Image => "image",
            AssetKind::Svg => "svg",
            AssetKind::Html => "html",
            AssetKind::Markdown => "markdown",
            AssetKind::Mermaid => "mermaid",
            AssetKind::Json => "json",
            AssetKind::Pdf => "pdf",
            AssetKind::Text => "text",
            AssetKind::Other => "other",
        }
    }

    /// The one "text asset" predicate: UTF-8 content a human can edit.
    pub fn is_text(self) -> bool {
        matches!(
            self,
            AssetKind::Svg
                | AssetKind::Html
                | AssetKind::Markdown
                | AssetKind::Mermaid
                | AssetKind::Json
                | AssetKind::Text
        )
    }

    /// Embeds with image syntax (`![…](…)`): raster images and SVG.
    pub fn embeds_as_image(self) -> bool {
        matches!(self, AssetKind::Image | AssetKind::Svg)
    }
}

impl std::fmt::Display for AssetKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A mirror-file state row (SPEC §5.2.1 / schema v1 `mirror_state`): the
/// content hash of the last generated file, for hand-edit detection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MirrorState {
    /// Relative to the project root.
    pub path: String,
    /// sha256 hex of the last generated content.
    pub hash: String,
    pub generated_at: String,
    /// `ticket.revision` when the file was generated.
    pub ticket_revision: String,
}

/// A counter row (schema v1 `counters`): per-project monotonic counters for
/// ID allocation (SPEC §4.1: "counter from 1, zero-padded to 4, never
/// reused" — zero-padding happens at render time, not here).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Counter {
    /// One of [`crate::store::CounterKind`]'s names.
    pub name: String,
    pub value: i64,
}

#[cfg(test)]
mod fold_tests {
    use super::{fold_status_history, StatusEntry};

    fn tokens(entries: &[StatusEntry]) -> Vec<String> {
        entries.iter().map(StatusEntry::token).collect()
    }

    fn fold(raw: &str, status: &str) -> Vec<String> {
        tokens(&fold_status_history(raw, status).expect("fold"))
    }

    const T1: &str = "2026-08-01T09:00:00Z";
    const T2: &str = "2026-08-02T09:00:00Z";
    const T3: &str = "2026-08-03T09:00:00Z";

    #[test]
    fn disorder_sorts_and_duplicates_drop() {
        let raw = format!("todo@{T1}\ndone@{T3}\ndoing@{T2}\ntodo@{T1}\ndoing@{T2}\n");
        assert_eq!(
            fold(&raw, "done"),
            [
                format!("todo@{T1}"),
                format!("doing@{T2}"),
                format!("done@{T3}")
            ]
        );
    }

    #[test]
    fn consecutive_repeats_keep_the_earliest() {
        let raw = format!("todo@{T1}\ntodo@{T2}\ndoing@{T3}\n");
        assert_eq!(
            fold(&raw, "doing"),
            [format!("todo@{T1}"), format!("doing@{T3}")]
        );
    }

    #[test]
    fn the_final_tie_puts_the_files_status_last() {
        let raw = format!("todo@{T1}\ndone@{T2}\ndoing@{T2}\n");
        assert_eq!(
            fold(&raw, "done"),
            [
                format!("todo@{T1}"),
                format!("doing@{T2}"),
                format!("done@{T2}")
            ]
        );
        assert_eq!(
            fold(&raw, "doing"),
            [
                format!("todo@{T1}"),
                format!("done@{T2}"),
                format!("doing@{T2}")
            ]
        );
        // An earlier tie keeps file order.
        let raw = format!("doing@{T1}\ntodo@{T1}\ndone@{T2}\n");
        assert_eq!(
            fold(&raw, "done"),
            [
                format!("doing@{T1}"),
                format!("todo@{T1}"),
                format!("done@{T2}")
            ]
        );
    }

    #[test]
    fn union_artifacts_fold_away() {
        // No final newline, CRLF, a BOM, blank lines, diff3 markers.
        let raw = format!(
            "\u{feff}todo@{T1}\r\n<<<<<<< ours\r\ndone@{T3}\r\n||||||| base\r\ntodo@{T1}\r\n\
             =======\r\n\r\ndoing@{T2}\r\n>>>>>>> theirs\r\n  done@{T3}"
        );
        assert_eq!(
            fold(&raw, "done"),
            [
                format!("todo@{T1}"),
                format!("doing@{T2}"),
                format!("done@{T3}")
            ]
        );
        assert!(fold("", "todo").is_empty());
        assert!(fold("\n\n=======\n", "todo").is_empty());
    }

    #[test]
    fn the_actor_slot_is_recorded_and_adopted_by_a_duplicate() {
        let raw = format!("todo@{T1}@alice%20b\ntodo@{T1}\n");
        assert_eq!(fold(&raw, "todo"), [format!("todo@{T1}@alice%20b")]);
        let raw = format!("todo@{T1}\ntodo@{T1}@alice%20b\n");
        let folded = fold_status_history(&raw, "todo").unwrap();
        assert_eq!(folded[0].actor.as_deref(), Some("alice b"));
    }

    #[test]
    fn actor_tokens_round_trip() {
        for actor in ["alice", "a b", "x@y", "100%", "tab\there", "Zoë (wt-1)"] {
            let entry = StatusEntry {
                status: "doing".to_string(),
                at: T1.to_string(),
                actor: Some(actor.to_string()),
            };
            let token = entry.token();
            assert!(
                !token.contains(' ') && token.matches('@').count() == 2,
                "{token}"
            );
            assert_eq!(StatusEntry::parse_token(&token), Some(entry));
        }
        assert_eq!(StatusEntry::new("todo", T1).token(), format!("todo@{T1}"));
        assert_eq!(
            StatusEntry::parse_token(&format!("todo@{T1}@%G1")),
            Some(StatusEntry::new("todo", T1))
        );
    }

    #[test]
    fn invalid_lines_fail_the_whole_fold() {
        for bad in [
            "todo".to_string(),
            "@2026-08-01T09:00:00Z".to_string(),
            format!("shipped@{T1}"),
            "todo@yesterday".to_string(),
            "todo@2026-08-01 09:00:00".to_string(),
            "<<<<<<<< eight".to_string(),
        ] {
            let raw = format!("todo@{T1}\n{bad}\n");
            assert!(fold_status_history(&raw, "todo").is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_fold_is_idempotent_over_its_render() {
        let raw = format!("doing@{T2}\ntodo@{T1}\ndone@{T3}\ndoing@{T2}\ndone@{T3}\ntodo@{T3}\n");
        let once = fold_status_history(&raw, "todo").unwrap();
        let rendered: String = once.iter().map(|e| format!("{}\n", e.token())).collect();
        assert_eq!(fold_status_history(&rendered, "todo").unwrap(), once);
    }
}
