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

/// The six ticket statuses (SPEC §4.1). Open/Closed group membership per
/// SPEC §3: `idea|backlog|todo|doing` = Open, `done|canceled` = Closed.
/// Lifecycle semantics (TCK-0004): transitions are free-form; entering a
/// Closed status sets `closed_at`, any transition out clears it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// `<SHORTCODE>-<suffix>`, e.g. `TCK-k3v9` (TCK-0128 hash id; legacy
    /// databases may still hold `TCK-0042` until `ticket migrate ids`).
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
    /// Composite revision hash ([`crate::hashes::revision`], TCK-0005).
    pub revision: String,
    pub description: String,
    pub spec: String,
    /// Soft-delete tombstone.
    pub deleted_at: Option<String>,
}

/// One status-history entry (TCK-0118): the ticket entered `status` at
/// `at` (canonical UTC). The previous status is the previous entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusEntry {
    pub status: String,
    pub at: String,
}

impl StatusEntry {
    /// The canonical `status@at` token — the frontmatter item and the
    /// storage column's unit (space-separated there).
    pub fn token(&self) -> String {
        format!("{}@{}", self.status, self.at)
    }

    /// Parse one `status@at` token; shape only (the status and timestamp
    /// are validated by the callers that need it). `None` on no `@`.
    pub fn parse_token(token: &str) -> Option<StatusEntry> {
        let (status, at) = token.trim().split_once('@')?;
        (!status.is_empty() && !at.is_empty()).then(|| StatusEntry {
            status: status.to_string(),
            at: at.to_string(),
        })
    }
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

/// A comment row (SPEC §4.2 / schema v1 `comments`). Author-blind by design.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Comment {
    /// `c-000123`.
    pub id: String,
    /// Owning ticket id.
    pub ticket: String,
    pub date: String,
    /// `desc` | `spec`.
    pub target: String,
    /// `desc_hash`/`spec_hash` of the document at comment time.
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
}

/// A question row (SPEC §4.3 / schema v1 `questions`). Author-blind by design.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Question {
    /// `q-000045`.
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

/// An asset row (TCK-0086, SPEC §5.3 / schema v6 `assets`): media attached
/// to a ticket. File-authoritative by design — the bytes live ONLY in the
/// mirror file `<task_dir>/<ID>-<slug>/assets/<filename>` (committed to
/// git); the row is metadata, with `sha256` the integrity anchor that lets
/// the sync engine verify/import bytes without the database holding a copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Asset {
    /// `a-000012`.
    pub id: String,
    /// Owning ticket id.
    pub ticket: String,
    /// Sanitized on-disk name (basename, control chars stripped, ≤
    /// [`crate::consts::ASSET_FILENAME_MAX_BYTES`] bytes) — unique among the
    /// ticket's live assets, and the last path segment of the mirror file.
    pub filename: String,
    /// Sniffed from magic bytes at add/import time (`image/png`,
    /// `application/octet-stream`, …) — never a client-claimed value.
    pub mime: String,
    /// Byte size of the mirror file.
    pub size: i64,
    /// Full 64-hex sha256 of the file bytes ([`crate::hashes::file_hash`]).
    pub sha256: String,
    /// Optional alt/caption text (searchable, and the markdown alt text).
    pub caption: Option<String>,
    /// Canonical UTC timestamp of the add.
    pub created_at: String,
    /// Soft-delete tombstone (`asset remove`).
    pub deleted_at: Option<String>,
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
