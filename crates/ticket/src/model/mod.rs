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

/// The five ticket priorities (TCK-0041): one coarse importance axis,
/// orthogonal to `status` (progress). `None_` is the default — most tickets
/// are unprioritized, and renders/mirrors treat it as absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Urgent,
    High,
    Medium,
    Low,
    None_,
}

impl Priority {
    /// Every priority in urgency order (the sort order: urgent first).
    pub const ALL: [Priority; 5] = [
        Priority::Urgent,
        Priority::High,
        Priority::Medium,
        Priority::Low,
        Priority::None_,
    ];

    /// The `|`-joined name list used in error messages and help text.
    pub const NAMES: &str = "urgent|high|medium|low|none";

    /// The canonical wire/storage spelling (`none` for the default — the
    /// column is NOT NULL, so absence is spelled, not NULL).
    pub fn as_str(self) -> &'static str {
        match self {
            Priority::Urgent => "urgent",
            Priority::High => "high",
            Priority::Medium => "medium",
            Priority::Low => "low",
            Priority::None_ => "none",
        }
    }

    /// Parse one priority name (case-sensitive; the schema CHECK is too).
    pub fn parse(s: &str) -> Option<Priority> {
        Priority::ALL.into_iter().find(|pr| pr.as_str() == s)
    }

    /// Sort rank: urgent sorts first, `none` last (SQL and SPA share the
    /// order; ties fall back to `num`).
    pub fn rank(self) -> u8 {
        match self {
            Priority::Urgent => 0,
            Priority::High => 1,
            Priority::Medium => 2,
            Priority::Low => 3,
            Priority::None_ => 4,
        }
    }
}

/// A ticket row (SPEC §4.1 / schema v1 `tickets`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ticket {
    /// `<SHORTCODE>-<number>`, e.g. `TCK-0042`.
    pub id: String,
    /// Per-project number, e.g. `42`; monotonic from 1, never reused.
    pub num: i64,
    pub title: String,
    /// `idea` | `backlog` | `todo` | `doing` | `done` | `canceled`.
    pub status: String,
    /// Slug into the theme registry, or `None`.
    pub theme: Option<String>,
    /// Target application release, or `None`.
    pub release: Option<i64>,
    /// Importance axis (TCK-0041), stored as the canonical word; `none`
    /// means unprioritized (the column is NOT NULL — see [`Priority`]).
    pub priority: String,
    /// Canonical UTC timestamp ([`crate::clock`]).
    pub created_at: String,
    pub modified_at: String,
    /// Set when entering a Closed status; cleared on reopen.
    pub closed_at: Option<String>,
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
