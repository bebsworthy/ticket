//! Ticket CRUD, ID allocation and lifecycle ops (TCK-0004, SPEC §4.1/§10).
//!
//! **ID allocation** (TCK-0128, SPEC §4.1): a random hash id
//! (`TCK-mapk`, [`crate::ids`]) drawn inside the same `BEGIN IMMEDIATE`
//! transaction as the INSERT (`SELECT randomblob(8)`, or the seeded
//! generator of [`Store::with_id_seed`] in tests): a draw that is already
//! a row or alias, or whose `<ID>-*` directory exists, is rejected and
//! redrawn. `num` survives as a **local, non-identity**
//! insertion sequence from `counters.ticket` (no reader orders by it —
//! TCK-0133 retired the board-rank seed); a rolled-back transaction rolls it back too. Ordering
//! is `(created_at, id)` everywhere `num` used to break ties.
//!
//! **Lifecycle:** entering a Closed status sets `closed_at` (refreshed on a
//! closed→closed transition, e.g. canceled→done), any transition out clears
//! it; transitions are otherwise free-form (SPEC §4.1). Every status
//! change (creation included) stamps `status_changed_at` (TCK-0108); a
//! same-status write never touches it. `modified_at` is
//! strictly monotonic per ticket via [`crate::clock::monotonic_after`].
//! Soft delete sets `deleted_at` and restore clears it — deliberately
//! without touching `modified_at`, so restore returns the *exact* prior
//! state (acceptance criterion); tombstoning is reversible bookkeeping, not
//! a content mutation.
//!
//! **Hashes:** every content-or-metadata mutation recomputes
//! `desc_hash`/`spec_hash`/`report_hash`/`revision` via [`crate::hashes::recompute_hashes`]
//! before persisting (TCK-0005) — the single write-path helper. Documents
//! are stored canonicalized, so the database, the hash input, and the future
//! mirror file hold the same bytes. Rows written before TCK-0005 (test data
//! only — the `pending:tck-0005` sentinel never shipped in a release) carry
//! the sentinel; **no migration ships**: the next write recomputes the three
//! columns and self-heals them. Soft delete/restore/purge recompute nothing
//! — they change no hashed field, and restore must return the exact prior
//! state.

use rusqlite::types::Value as SqlValue;
use rusqlite::{params, Connection};

use crate::clock::{monotonic_after, now_utc};
use crate::comments::ReanchorReport;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::{canonicalize_document, recompute_hashes};
use crate::model::{encode_status_history, Lease, StatusEntry, Ticket, TicketStatus};

use super::rank::{self, RankExhausted};
use super::readiness::ready_clause;
use super::{map_ticket, Store};

/// The result of a content write: the `(old, new)` ticket pair TCK-0006
/// returned, grown by the TCK-0014 re-anchoring report of the target
/// document's comments (default/empty when the write was a canonical no-op
/// or the target has no comments) — the command layer extends the summary
/// line from it.
#[derive(Debug, Clone)]
pub struct ContentWrite {
    pub old: Ticket,
    pub new: Ticket,
    pub reanchor: ReanchorReport,
}

/// Input for [`Store::create_ticket`]: everything `task new` accepts.
#[derive(Debug, Clone)]
pub struct NewTicket {
    pub title: String,
    pub status: TicketStatus,
    /// Slug into the theme registry; must exist unless `None`.
    pub theme: Option<String>,
    /// Target application release.
    pub release: Option<i64>,
}

/// What a new ticket starts with (TCK-e97g: a template's). Canonicalized on
/// write, like any content.
#[derive(Debug, Clone, Default)]
pub struct NewDocuments {
    pub description: String,
    pub spec: String,
}

/// Input for [`Store::adopt_ticket`] (TCK-0017 mirror adoption): a ticket
/// created FROM a hand-authored mirror directory, preserving the file's
/// identity — the id comes from the directory/frontmatter (TCK-0128: the
/// local `num` is allocated, never parsed out of the id),
/// and the timestamps come from the frontmatter instead of `now`. The
/// caller (mirror::import) has already validated the shapes; the store
/// re-runs the same validations as [`Store::create_ticket`] so no path
/// around them exists.
#[derive(Debug, Clone)]
pub struct AdoptTicket {
    pub id: String,
    /// TCK-0128: the file's `was:` line — the legacy id this ticket was
    /// migrated from in another clone. Recorded as an alias in the same
    /// transaction (the caller checked the legacy shape; an alias already
    /// pointing elsewhere is a Conflict here).
    pub was: Option<String>,
    pub title: String,
    pub status: TicketStatus,
    pub theme: Option<String>,
    pub release: Option<i64>,
    pub created_at: String,
    pub modified_at: String,
    pub closed_at: Option<String>,
    /// TCK-0108: the frontmatter's `status_changed:`, already defaulted by
    /// the caller when the file lacks it (`closed`, else `modified`).
    pub status_changed_at: String,
    /// TCK-0118: the frontmatter's `history:`, already validated by the
    /// caller (its last entry is `(status, status_changed_at)`); empty when
    /// the file lacks the line (a legacy ticket).
    pub status_history: Vec<StatusEntry>,
    /// TCK-0133: the file's `rank:` as a canonical key (the caller checked
    /// its range). Used only for an open status; `None` (no line, a bare
    /// line, or a closed status) appends to the column tail.
    pub card_rank: Option<String>,
    pub description: String,
    pub spec: String,
    /// TCK-z7vr: `report.md`, empty when the directory has none.
    pub report: String,
    /// TCK-0132: the file's `deleted:` stamp (validated canonical by the
    /// caller) — the row is adopted tombstoned, never resurrected.
    pub deleted_at: Option<String>,
    /// TCK-0137: the file's `assignee:` (validated by the caller).
    pub assignee: Option<String>,
}

/// Where a ticket lands inside its (target) board column — the PATCH
/// `position` field (TCK-0080; the SPA's drag surface — and, since
/// TCK-0122 reversed q-000020, the CLI's `move <status> --top|--bottom`
/// and `update`'s `position` key). `Bottom` is the
/// default for every plain move: entering a column appends after its
/// current last card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardPosition {
    /// Before the column's first card.
    Top,
    /// After the column's last card (the move default).
    Bottom,
    /// Immediately after the named ticket (must be in the same column).
    After(String),
    /// Immediately before the named ticket (must be in the same column).
    Before(String),
}

/// A merge-patch over the updatable ticket fields (TCK-0004 update): each
/// entry is the *new* value; `Some(None)` on an optional field means "clear"
/// (JSON `null`); `None` on the outer level means "key absent, keep".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TicketPatch {
    pub title: Option<String>,
    pub status: Option<TicketStatus>,
    pub theme: Option<Option<String>>,
    pub release: Option<Option<i64>>,
    /// Where to place the card in its (target) column. Meaningful alone
    /// (a same-column reorder) or alongside `status` (a positioned move);
    /// a move without it appends to the target column.
    pub position: Option<BoardPosition>,
    /// TCK-0137: set (`Some(Some)`) or clear (`Some(None)`) the assignee.
    pub assignee: Option<Option<String>>,
    /// TCK-0137 precondition (not a field): the revision the writer last
    /// read. A stored revision that differs is a Conflict — nothing is
    /// written.
    pub expect_revision: Option<String>,
    /// TCK-0137 compare-and-set guard (not a field): the assignee the row
    /// must hold (`Some(None)` = unassigned). The final UPDATE carries it
    /// as `AND assignee IS ?`, and its rows-affected count is the verdict.
    pub expect_assignee: Option<Option<String>>,
    /// TCK-s19b (not a field): the reason of the status change, appended as
    /// a note on the entry the write ends on. Needs `status`.
    pub reason: Option<String>,
}

/// Which tickets a [`Store::claim`] takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimMode {
    /// `claim`: an unassigned one.
    Unassigned,
    /// `next --claim`: one that is still ready, so unassigned or under an
    /// expired lease.
    Ready,
    /// `reclaim`: only one under an expired lease.
    Expired,
}

/// One claim ([`Store::claim`]).
#[derive(Debug, Clone)]
pub struct ClaimRequest<'a> {
    pub actor: &'a str,
    pub mode: ClaimMode,
    /// The note on the status change (TCK-s19b).
    pub reason: Option<&'a str>,
    /// The lease, in seconds (TCK-6whs); `None` is no lease, except that an
    /// agent taking over an expired one keeps its length.
    pub ttl: Option<i64>,
}

impl<'a> ClaimRequest<'a> {
    pub fn new(actor: &'a str, mode: ClaimMode) -> ClaimRequest<'a> {
        ClaimRequest {
            actor,
            mode,
            reason: None,
            ttl: None,
        }
    }
}

impl TicketPatch {
    /// True when no key of the whitelist is present (the preconditions
    /// `expect_revision`/`expect_assignee` and the `reason` are not keys).
    pub fn is_empty(&self) -> bool {
        TicketPatch {
            expect_revision: None,
            expect_assignee: None,
            reason: None,
            ..self.clone()
        } == TicketPatch::default()
    }
}

/// Links derived for one ticket (SPEC §4.4: `blocked_by` is derived, never
/// stored). Rendered by `task <ID>`; the link CLI lands in TCK-0007.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TicketLinks {
    /// This ticket blocks each of these.
    pub blocks: Vec<String>,
    /// Derived inverse of `blocks`.
    pub blocked_by: Vec<String>,
    pub related: Vec<String>,
    /// TCK-0116: the stored parent (mirrored as `parent:` on the child).
    pub parent: Option<String>,
    /// TCK-0116: the derived children (tombstoned ones included — purge
    /// regenerates every one of them), `(created_at, id)` order. Never mirrored.
    pub children: Vec<String>,
}

/// Open-item counts for one ticket's `show` (comments TCK-0013, questions
/// TCK-0015; the count queries exist now so `show` never churns). The open
/// ids ride along so the markdown counts line can name them
/// (`open questions: 2 (q-000045, q-000049)`) without a second round-trip.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TicketCounts {
    pub open_comments: i64,
    pub open_questions: i64,
    /// Ids of the open questions, id-ascending (rendered inline when
    /// `open_questions > 0`).
    pub open_question_ids: Vec<String>,
    /// TCK-97av: the blocking ones among `open_question_ids` (the counts
    /// line marks them `q-… blocking`).
    pub open_blocking_question_ids: Vec<String>,
    /// TCK-6cbv: the flagged ones among `open_question_ids` (the counts
    /// line marks them `q-… clarify`).
    pub open_clarify_question_ids: Vec<String>,
    /// Ids of the open, non-deleted comments (JSON payload only — the
    /// markdown counts line carries a bare comment count).
    pub open_comment_ids: Vec<String>,
}

/// Soft-delete visibility for [`Store::list_tickets`]. The default excludes
/// tombstones (what `ticket list` shows); `--all` maps to [`Include`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DeletedFilter {
    #[default]
    Exclude,
    Include,
    Only,
}

/// Store-level list filters consumed by the `list` command (TCK-0009) and by
/// tests here. All fields AND together; empty vecs mean "no filter".
#[derive(Debug, Clone, Default)]
pub struct TicketFilter {
    /// Status IN (…) — up to six values.
    pub statuses: Vec<String>,
    /// Theme slug IN (…).
    pub themes: Vec<String>,
    /// Exact release match.
    pub release: Option<i64>,
    /// TCK-0116: direct children of this parent id only.
    pub parent: Option<String>,
    /// Only Open statuses (idea|backlog|todo|doing).
    pub open_only: bool,
    /// Only Closed statuses (done|canceled).
    pub closed_only: bool,
    /// TCK-p3gf: only tickets that can start now (SPEC §4.4 *Readiness*,
    /// [`super::readiness`]) — never a closed or deleted one.
    pub ready: bool,
    /// TCK-yj16: only these.
    pub ids: Option<Vec<String>>,
    /// Deleted-ticket visibility (default: exclude).
    pub deleted: DeletedFilter,
    /// Maximum rows (applied in SQL).
    pub limit: Option<usize>,
    /// Row order (TCK-0092) — the limit window keeps the FIRST rows of
    /// this order, so it decides which tickets a capped list shows.
    pub order: TicketOrder,
}

/// Row order for [`Store::list_tickets`] / [`Store::list_tickets_with_counts`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TicketOrder {
    /// Creation order: `created_at` ascending, `id` breaking ties
    /// (TCK-0128 — `num` is a per-clone sequence, so it no longer orders
    /// anything two clones must agree on). `list --sort created`.
    #[default]
    Created,
    /// Most recently closed first: `closed_at` descending (SQLite sorts a
    /// NULL last under DESC), `(created_at, id)` descending breaking ties — the board's
    /// closed-column order (SPEC §7, q-000019). TCK-0092: the API's
    /// closed-scoped lists use it so the window keeps the NEWEST closes.
    ClosedRecent,
    /// Board order (TCK-0122) — `ticket list`'s default: the open lanes
    /// most active first (doing, todo, backlog, idea — the SPA list
    /// view's section order, TCK-0112), each by `card_rank` (`(created_at,
    /// id)` breaking ties, like [`Store::board_sections`]); then done and
    /// canceled, each most recently closed first (q-000019), `(created_at,
    /// id)` descending on ties exactly like [`TicketOrder::ClosedRecent`] — a
    /// closed row's leftover rank, if any, is ignored.
    Board,
}

impl TicketOrder {
    pub(super) fn sql(self) -> &'static str {
        match self {
            TicketOrder::Created => " ORDER BY created_at, id",
            TicketOrder::ClosedRecent => " ORDER BY closed_at DESC, created_at DESC, id DESC",
            TicketOrder::Board => {
                " ORDER BY CASE tickets.status WHEN 'doing' THEN 0 WHEN 'todo' THEN 1 \
                 WHEN 'backlog' THEN 2 WHEN 'idea' THEN 3 WHEN 'done' THEN 4 ELSE 5 END, \
                 CASE WHEN tickets.status IN ('idea','backlog','todo','doing') \
                 THEN tickets.card_rank END, \
                 CASE WHEN tickets.status IN ('idea','backlog','todo','doing') \
                 THEN tickets.created_at END, \
                 CASE WHEN tickets.status IN ('idea','backlog','todo','doing') \
                 THEN tickets.id END, tickets.closed_at DESC, tickets.created_at DESC, \
                 tickets.id DESC"
            }
        }
    }
}

/// What a purge removed — printed so agents can verify the cascade.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PurgeReport {
    pub id: String,
    pub comments: usize,
    pub questions: usize,
    pub suggestions: usize,
    pub links: usize,
    /// Asset rows deleted with the ticket (TCK-0086); their mirror
    /// files go with the directory in `mirror::purge_ticket`.
    pub assets: usize,
}

/// One `ticket list` row: the ticket plus its total link count (blocks +
/// derived blocked-by + related) for the `Rel` column (TCK-0009), and the
/// board-badge inputs (TCK-0097) — the list rows carry them so a board
/// renders every card's badges from ONE fetch per group, never a per-card
/// `task show`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedTicket {
    pub ticket: Ticket,
    pub links: i64,
    /// Open questions (status `open`) — the card's `NQ` badge.
    pub open_questions: i64,
    /// Every blocked-by edge (the `blocked_by` list's length).
    pub total_blockers: i64,
    /// Blocked-by edges whose blocker is still Open (idea|backlog|todo|
    /// doing) and not soft-deleted — a done/canceled (or tombstoned)
    /// blocker no longer blocks (TCK-0093's badge semantics).
    pub open_blockers: i64,
    /// TCK-0116: the stored parent id (tombstoned parents included).
    pub parent: Option<String>,
    /// TCK-0116: live children in an Open status.
    pub children_open: i64,
    /// TCK-0116: live children (tombstones excluded, the TCK-0093 rule).
    pub children_total: i64,
    /// TCK-0116: the suggested parent status over the live children
    /// (`None` without any) — SPEC §4.4's rule.
    pub suggested_status: Option<String>,
    /// TCK-0122: the 1-based position in the ticket's board column (the
    /// [`Store::board_sections`] order — rank, `(created_at, id)` breaking ties),
    /// computed over the WHOLE column whatever the list filters; `None`
    /// for closed and soft-deleted tickets (no column order).
    pub board_position: Option<i64>,
}

/// Which markdown body a content write targets (`desc`/`spec`/`report`
/// commands, TCK-0006, TCK-z7vr), and which one a comment anchors to
/// (SPEC §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentTarget {
    Desc,
    Spec,
    Report,
}

impl ContentTarget {
    /// The command/JSON spelling (`desc` | `spec` | `report`).
    pub fn as_str(self) -> &'static str {
        match self {
            ContentTarget::Desc => "desc",
            ContentTarget::Spec => "spec",
            ContentTarget::Report => "report",
        }
    }

    /// Parse the CLI spelling (comment `--target` and friends);
    /// case-sensitive like every other enum surface.
    pub fn parse(raw: &str) -> Option<ContentTarget> {
        match raw {
            "desc" => Some(ContentTarget::Desc),
            "spec" => Some(ContentTarget::Spec),
            "report" => Some(ContentTarget::Report),
            _ => None,
        }
    }

    /// The document of `ticket` this target names.
    pub fn document(self, ticket: &Ticket) -> &str {
        match self {
            ContentTarget::Desc => &ticket.description,
            ContentTarget::Spec => &ticket.spec,
            ContentTarget::Report => &ticket.report,
        }
    }

    /// The stored hash of that document.
    pub fn hash(self, ticket: &Ticket) -> &str {
        match self {
            ContentTarget::Desc => &ticket.desc_hash,
            ContentTarget::Spec => &ticket.spec_hash,
            ContentTarget::Report => &ticket.report_hash,
        }
    }

    /// What messages call the document (`desc` is the `description`).
    pub fn doc_name(self) -> &'static str {
        match self {
            ContentTarget::Desc => "description",
            other => other.as_str(),
        }
    }
}

/// The LEGACY id shape (pre-TCK-0128): `<SHORTCODE>-<number>` with the
/// number zero-padded to 4 below 10000 and plain digits at/above. No new
/// id is ever formatted this way since TCK-0128 (hash ids, [`crate::ids`]);
/// it stays for the legacy-shape parsers and tests that build pre-migration
/// mirrors.
pub fn format_ticket_id(shortcode: &str, num: i64) -> String {
    format!("{shortcode}-{:0>4}", num)
}

/// How many draws [`create_ticket_tx`] makes before it gives up (a
/// Conflict), and after how many rejected draws it adds one character to
/// the suffix (TCK-0128).
const ID_DRAW_ATTEMPTS: usize = 32;
const ID_DRAW_WIDEN_EVERY: usize = 8;

impl Store {
    /// Create a ticket, allocating its hash id inside the same
    /// `BEGIN IMMEDIATE` transaction as the INSERT (TCK-0128; see
    /// [`create_ticket_tx`]). `created_at = modified_at = now`;
    /// `closed_at = now` when the initial status is Closed.
    pub fn create_ticket(&self, shortcode: &str, input: NewTicket) -> Result<Ticket, TicketError> {
        self.create_ticket_vacant(shortcode, input, &|_| Ok(()))
    }

    /// [`Store::create_ticket`] with the TCK-0102 mirror-safety guard the
    /// caller derives from the task dir (the store stays SQL-only):
    /// `vacant` is called with each drawn id INSIDE the transaction, before
    /// the INSERT; a Conflict (the caller's "a `<ID>-*` directory already
    /// exists") rejects that draw and the allocation draws again, so a new
    /// ticket can never adopt — and rename — someone else's directory
    /// through the mirror's filesystem-scan fallback. Any other error rolls
    /// the whole allocation back. (TCK-0128 retired the TCK-0102 number
    /// floor: random ids need none.)
    pub fn create_ticket_vacant(
        &self,
        shortcode: &str,
        input: NewTicket,
        vacant: &dyn Fn(&str) -> Result<(), TicketError>,
    ) -> Result<Ticket, TicketError> {
        self.create_ticket_with_parent(shortcode, input, vacant, None)
    }

    /// [`Store::create_ticket_vacant`] plus TCK-0116's `--parent`: the
    /// parent edge is inserted (and validated — exists, live, this
    /// project) in the SAME transaction as the ticket, so a refused parent
    /// creates nothing.
    pub fn create_ticket_with_parent(
        &self,
        shortcode: &str,
        input: NewTicket,
        vacant: &dyn Fn(&str) -> Result<(), TicketError>,
        parent: Option<&str>,
    ) -> Result<Ticket, TicketError> {
        self.create_ticket_keyed(
            shortcode,
            input,
            NewDocuments::default(),
            vacant,
            parent,
            None,
        )
        .map(|(ticket, _)| ticket)
    }

    /// [`Store::create_ticket_with_parent`] plus TCK-218a's `--key`: in the
    /// SAME transaction, a key that already names a ticket returns that
    /// ticket untouched (`false`: nothing was created) before the rest of
    /// the input is looked at; a new key is recorded with the new ticket.
    pub fn create_ticket_keyed(
        &self,
        shortcode: &str,
        input: NewTicket,
        documents: NewDocuments,
        vacant: &dyn Fn(&str) -> Result<(), TicketError>,
        parent: Option<&str>,
        key: Option<&str>,
    ) -> Result<(Ticket, bool), TicketError> {
        validate_title(&input.title)?;
        if let Some(key) = key {
            super::keys::validate_key(key)?;
        }
        let actor = self.actor();
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            if let Some(key) = key {
                if let Some(id) = super::keys::ticket_of_key(conn, key)? {
                    return Ok((require_ticket(conn, &id)?, false));
                }
            }
            let ticket =
                create_ticket_tx(conn, shortcode, input, documents, actor, vacant, &|| {
                    self.draw_id_bits()
                })?;
            if let Some(parent) = parent {
                super::parents::parent_set_tx(conn, &ticket.id, parent)?;
            }
            if let Some(key) = key {
                super::keys::record_key_tx(conn, key, &ticket.id)?;
            }
            Ok((ticket, true))
        })();
        self.finish_tx(result)
    }

    /// A fresh id nothing can collide with (TCK-0103's `<NEXT-ID>` hint,
    /// TCK-0128): a draw by the allocation rules — not a row's id, not an
    /// alias target, and `vacant` (no `<ID>-*` directory). Read-only: the
    /// id is not reserved.
    pub fn fresh_ticket_id(
        &self,
        shortcode: &str,
        vacant: &dyn Fn(&str) -> Result<(), TicketError>,
    ) -> Result<String, TicketError> {
        draw_ticket_id(&self.conn, shortcode, vacant, &|| self.draw_id_bits())
    }

    /// Every ticket id, tombstones included (TCK-0134: the pre-flight's
    /// "is this task-dir directory unknown?" set — one narrow scan).
    pub fn ticket_id_set(&self) -> Result<std::collections::HashSet<String>, TicketError> {
        let mut stmt = self.conn.prepare("SELECT id FROM tickets")?;
        let ids = stmt
            .query_map((), |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<std::collections::HashSet<String>>>()?;
        Ok(ids)
    }

    /// Adopt a ticket from a hand-authored mirror directory (TCK-0017):
    /// same transactional shape as [`Store::create_ticket`] — validation,
    /// hash computation, INSERT and FTS indexing in one `BEGIN IMMEDIATE` —
    /// but the row PRESERVES the file's identity: the id/number are taken
    /// as given (the caller guarantees the `<shortcode>-<number>` shape and
    /// that no row exists; the transaction re-checks existence), and the
    /// timestamps are the frontmatter's, not `now`. The ticket counter is
    /// floored to the adopted number (`counter = max(counter, num)`), so
    /// the next `task new` never reuses or undercuts an adopted id — gaps
    /// below the floor are expected and permanent, exactly like purge gaps.
    pub fn adopt_ticket(&self, input: AdoptTicket) -> Result<Ticket, TicketError> {
        validate_title(&input.title)?;
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = adopt_ticket_tx(conn, input);
        self.finish_tx(result)
    }

    /// Apply a merge-patch in one transaction: read → validate → write the
    /// changed columns → re-read, all under the write lock. Returns
    /// `(before, after)` so callers can render `changed:` lines. A patch
    /// that changes nothing performs no write (and does not bump
    /// `modified_at`). Mutating a soft-deleted ticket is refused — restore
    /// it first.
    pub fn update_ticket(
        &self,
        id: &str,
        patch: &TicketPatch,
    ) -> Result<(Ticket, Ticket), TicketError> {
        validate_patch(&self.conn, patch)?;
        self.update_ticket_rekeyed(id, patch)
            .map(|(old, new, _)| (old, new))
    }

    /// [`Store::update_ticket`] that also returns the ids of the OTHER
    /// cards an exhausted rank gap re-keyed (TCK-0133: the narrow
    /// re-space, [`rank::respace_window`]) — their `ticket.md` `rank:`
    /// lines changed, so the caller regenerates their mirrors too.
    pub fn update_ticket_rekeyed(
        &self,
        id: &str,
        patch: &TicketPatch,
    ) -> Result<(Ticket, Ticket, Vec<String>), TicketError> {
        validate_patch(&self.conn, patch)?;
        let actor = self.actor();
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let mut rekeyed = Vec::new();
        let result = reasoned_update_tx(conn, id, patch, actor.as_deref(), &mut rekeyed);
        self.finish_tx(result).map(|(old, new)| (old, new, rekeyed))
    }

    /// `claim` (TCK-0137): assignee = `actor` and status `doing` in ONE
    /// guarded UPDATE (`AND assignee IS NULL`; rows-affected is the
    /// verdict). Strict: a ticket already held — by anyone, `actor`
    /// included — is a Conflict naming the holder (details
    /// `{assignee}`); a Closed or soft-deleted ticket is Invalid. The
    /// status entry the move appends records `actor`. Third value: the
    /// re-keyed neighbours ([`Store::update_ticket_rekeyed`]). `reason` is
    /// the move's note (TCK-s19b). No lease ([`Store::claim`]).
    pub fn claim_ticket(
        &self,
        id: &str,
        actor: &str,
        reason: Option<&str>,
    ) -> Result<(Ticket, Ticket, Vec<String>), TicketError> {
        self.claim(
            id,
            &ClaimRequest {
                reason,
                ..ClaimRequest::new(actor, ClaimMode::Unassigned)
            },
        )
    }

    /// [`Store::claim_ticket`] for `next --claim` (TCK-sc5p): a ticket that
    /// got an open blocker or blocking question since it was picked is a
    /// lost claim (Conflict), judged in the same transaction.
    pub fn claim_ready_ticket(
        &self,
        id: &str,
        actor: &str,
    ) -> Result<(Ticket, Ticket, Vec<String>), TicketError> {
        self.claim(id, &ClaimRequest::new(actor, ClaimMode::Ready))
    }

    /// Take a ticket as [`ClaimRequest`] asks, in one transaction. A claim
    /// whose lease expired is taken over by compare-and-set on its holder;
    /// the first one in gets a new claim, so a second one finds no expired
    /// lease (TCK-6whs).
    pub fn claim(
        &self,
        id: &str,
        request: &ClaimRequest<'_>,
    ) -> Result<(Ticket, Ticket, Vec<String>), TicketError> {
        let actor = request.actor;
        crate::actor::validate("actor", actor)?;
        let mut patch = TicketPatch {
            status: Some(TicketStatus::Doing),
            assignee: Some(Some(actor.to_string())),
            expect_assignee: Some(None),
            reason: request.reason.map(str::to_string),
            ..TicketPatch::default()
        };
        validate_patch(&self.conn, &patch)?;
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let mut rekeyed = Vec::new();
        let result = (|| {
            let old = require_ticket(conn, id)?;
            if old.deleted_at.is_some() {
                return Err(deleted_mutation_error(id, &old));
            }
            if TicketStatus::parse(&old.status).is_some_and(TicketStatus::is_closed) {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "{id} is {} — a closed ticket cannot be claimed (reopen it first: \
                         `ticket task {id} move todo`)",
                        old.status
                    ),
                )
                .with_details(serde_json::json!({ "status": old.status, "claim": "lost" })));
            }
            if request.mode == ClaimMode::Ready {
                // The holder is left to the guarded UPDATE below.
                let reasons = super::readiness::not_ready_tx(conn, id)?;
                if !reasons.blockers().is_empty() || !reasons.questions().is_empty() {
                    return Err(TicketError::new(
                        ErrorKind::Conflict,
                        format!("{id} is no longer ready: {reasons}"),
                    )
                    .with_details(
                        serde_json::json!({ "reasons": reasons.json(), "claim": "lost" }),
                    ));
                }
            }
            let expired = old.lease.as_ref().filter(|lease| lease.expired());
            let inherited = match (request.mode, expired) {
                (ClaimMode::Unassigned, Some(lease)) => return Err(expired_error(&old, lease)),
                (ClaimMode::Unassigned, None) | (ClaimMode::Ready, None) => None,
                (ClaimMode::Expired, None) => return Err(not_expired_error(&old)),
                (ClaimMode::Ready | ClaimMode::Expired, Some(lease)) => {
                    patch.expect_assignee = Some(old.assignee.clone());
                    // An agent's claim stays under a lease; a human's has
                    // one only when asked for.
                    crate::actor::is_agent(actor).then_some(lease.ttl)
                }
            };
            let (old, _) = reasoned_update_tx(conn, id, &patch, Some(actor), &mut rekeyed)?;
            let new = super::leases::start_tx(conn, id, request.ttl.or(inherited))?;
            Ok((old, new))
        })();
        self.finish_tx(result).map(|(old, new)| (old, new, rekeyed))
    }

    /// `unclaim` (TCK-0137): clear the assignee when it is `actor`
    /// (compare-and-set, the same guarded UPDATE as [`Store::claim_ticket`]).
    /// The status is untouched. A ticket held by someone else, or no
    /// longer held, is a Conflict (details `{assignee}`); the command
    /// layer turns "not held" into its no-op.
    pub fn unclaim_ticket(&self, id: &str, actor: &str) -> Result<(Ticket, Ticket), TicketError> {
        let patch = TicketPatch {
            assignee: Some(None),
            expect_assignee: Some(Some(actor.to_string())),
            ..TicketPatch::default()
        };
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let mut rekeyed = Vec::new();
        let result = update_ticket_tx(conn, id, &patch, None, None, Some(actor), &mut rekeyed);
        self.finish_tx(result)
    }

    /// [`Store::update_ticket`] for the mirror importer (TCK-0108): when the
    /// patch changes the status, `status_changed_at` takes `status_stamp`
    /// (the file's `status_changed:` — the moment the move happened in the
    /// clone that made it) instead of `now`. Ignored when the status does
    /// not change: the stamp only ever moves with the status. The caller
    /// validates the stamp's shape; a `None` stamp is plain `update_ticket`.
    /// TCK-j36d: entering a Closed status sets `closed_at` to the same
    /// resolved stamp (this one, or the history's last entry below) — never
    /// the import time.
    ///
    /// TCK-0118: `history`, when given, REPLACES the status history (the
    /// file's `history:` — a pull of another clone's moves, or a hand edit
    /// of the list) and `status_changed_at` follows its last entry, which
    /// must name the resulting status (an `Invalid` error otherwise; the
    /// caller validated shape and order). `None` keeps the ordinary rule: a
    /// status change appends one entry.
    ///
    /// TCK-0133: the third value lists the other cards a re-space
    /// re-keyed (see [`Store::update_ticket_rekeyed`]).
    pub fn update_ticket_imported(
        &self,
        id: &str,
        patch: &TicketPatch,
        status_stamp: Option<&str>,
        history: Option<&[StatusEntry]>,
    ) -> Result<(Ticket, Ticket, Vec<String>), TicketError> {
        validate_patch(&self.conn, patch)?;
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let mut rekeyed = Vec::new();
        // TCK-0137: an import records no actor — its history comes from
        // the file.
        let result = update_ticket_tx(conn, id, patch, status_stamp, history, None, &mut rekeyed);
        self.finish_tx(result).map(|(old, new)| (old, new, rekeyed))
    }

    /// Set one ticket's board rank from its `ticket.md` `rank:` line
    /// (TCK-0133 import): `key` is a canonical key the caller validated
    /// (`None` drops the rank). Like every board write it bumps
    /// `modified_at` (strictly monotonic) and never the revision — order
    /// is not revision-covered (`hashes.rs`). A key equal to the stored
    /// one writes nothing. Returns whether the row changed. Equal keys
    /// across cards are legal (two clones appending to one tail): reads
    /// break ties by `(created_at, id)` and the next insert between them
    /// re-spaces the run.
    pub fn set_card_rank_imported(&self, id: &str, key: Option<&str>) -> Result<bool, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let old = require_ticket(conn, id)?;
            if old.deleted_at.is_some() {
                return Err(deleted_mutation_error(id, &old));
            }
            if old.card_rank.as_deref() == key {
                return Ok(false);
            }
            conn.execute(
                "UPDATE tickets SET card_rank = ?1, modified_at = ?2 WHERE id = ?3",
                params![key, monotonic_after(&old.modified_at, &now_utc()), id],
            )?;
            Ok(true)
        })();
        self.finish_tx(result)
    }

    /// Replace the description — the `edit` $EDITOR path; thin wrapper over
    /// the shared [`Store::set_ticket_content`] (TCK-0006).
    pub fn set_ticket_description(
        &self,
        id: &str,
        description: &str,
    ) -> Result<ContentWrite, TicketError> {
        self.set_ticket_content(id, ContentTarget::Desc, description)
    }

    /// The ONE content write path for `desc`/`spec` (TCK-0006 spec:
    /// "shared content-write path, no duplicated logic"): canonicalize →
    /// refuse soft-deleted → canonical-equality no-op → recompute via the
    /// single hash helper → bump `modified_at` (strictly monotonic) →
    /// persist. The document is stored **canonicalized** (TCK-0005): the
    /// database, the hash input, and the future mirror file hold the same
    /// bytes. Content changed → that document's hash and `revision` change;
    /// the other document's hash reproduces itself. Writing a document
    /// canonically identical to the stored one performs no write at all.
    /// Append composition (existing + blank line + new) happens at the
    /// command layer, which calls this with the joined text.
    ///
    /// **TCK-0014:** a real write re-anchors the target document's comments
    /// inside the SAME transaction (the ticket row and the comment rows are
    /// atomic — a failure in either rolls both back, pinned by the poison
    /// test); the report rides the returned [`ContentWrite`] so the command
    /// layer can extend the summary line. A no-op write re-anchors nothing.
    pub fn set_ticket_content(
        &self,
        id: &str,
        target: ContentTarget,
        content: &str,
    ) -> Result<ContentWrite, TicketError> {
        self.set_ticket_content_expecting(id, target, content, None)
    }

    /// [`Store::set_ticket_content`] with TCK-0137's stale-write check:
    /// `expect_revision`, when given, must equal the stored revision —
    /// otherwise a Conflict ([`stale_revision_error`]) and nothing is
    /// written. Checked inside the same transaction, before the no-op test.
    pub fn set_ticket_content_expecting(
        &self,
        id: &str,
        target: ContentTarget,
        content: &str,
        expect_revision: Option<&str>,
    ) -> Result<ContentWrite, TicketError> {
        self.rewrite_ticket_content(id, target, expect_revision, |_| Ok(content.to_string()))
    }

    /// [`Store::set_ticket_content_expecting`] with the new document made
    /// from the stored one, inside the transaction (TCK-0acv). An error of
    /// `edit` writes nothing.
    pub fn rewrite_ticket_content(
        &self,
        id: &str,
        target: ContentTarget,
        expect_revision: Option<&str>,
        edit: impl FnOnce(&str) -> Result<String, TicketError>,
    ) -> Result<ContentWrite, TicketError> {
        let column = match target {
            ContentTarget::Desc => "description",
            ContentTarget::Spec => "spec",
            ContentTarget::Report => "report",
        };
        let update_sql = format!(
            "UPDATE tickets SET {column} = ?1, modified_at = ?2, desc_hash = ?3, spec_hash = ?4, \
             report_hash = ?5, revision = ?6 WHERE id = ?7"
        );
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let old = require_ticket(conn, id)?;
            if old.deleted_at.is_some() {
                return Err(deleted_mutation_error(id, &old));
            }
            if let Some(expected) = expect_revision {
                if old.revision != expected {
                    return Err(stale_revision_error(id, expected, &old.revision));
                }
            }
            let canonical = canonicalize_document(&edit(target.document(&old))?);
            if canonical == target.document(&old) {
                return Ok(ContentWrite {
                    old: old.clone(),
                    new: old,
                    reanchor: ReanchorReport::default(),
                });
            }
            let old_doc = target.document(&old).to_string();
            let mut next = old.clone();
            match target {
                ContentTarget::Desc => next.description = canonical,
                ContentTarget::Spec => next.spec = canonical,
                ContentTarget::Report => next.report = canonical,
            }
            next.modified_at = monotonic_after(&old.modified_at, &now_utc());
            recompute_hashes(&mut next);
            conn.execute(
                &update_sql,
                params![
                    target.document(&next),
                    next.modified_at,
                    next.desc_hash,
                    next.spec_hash,
                    next.report_hash,
                    next.revision,
                    id
                ],
            )?;
            // TCK-0014: re-anchor in THIS transaction — comment rows and the
            // doc row commit (or roll back) together.
            let reanchor = super::comments::reanchor_in_tx(
                conn,
                id,
                target,
                &old_doc,
                target.document(&next),
            )?;
            // TCK-0016: the ONE content write path reindexes — `desc`/`spec`/`report`
            // set/append/patch (and `edit`, which routes through here) stay
            // searchable. The canonical no-op above returns before this.
            super::fts::reindex_ticket_in_tx(conn, id)?;
            let new = require_ticket(conn, id)?;
            Ok(ContentWrite { old, new, reanchor })
        })();
        self.finish_tx(result)
    }

    /// Soft-delete: sets `deleted_at` (only that column — see module docs).
    /// Returns the tombstoned ticket. Already-deleted → Invalid.
    pub fn soft_delete_ticket(&self, id: &str) -> Result<Ticket, TicketError> {
        self.soft_delete_ticket_at(id, &now_utc())
    }

    /// [`Store::soft_delete_ticket`] with an explicit stamp (TCK-0132: an
    /// imported `deleted:` keeps the other clone's time).
    pub fn soft_delete_ticket_at(&self, id: &str, stamp: &str) -> Result<Ticket, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let old = require_ticket(conn, id)?;
            if old.deleted_at.is_some() {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "ticket {id} is already deleted (at {}) — restore it, or pass --purge \
                         to remove it permanently",
                        old.deleted_at.as_deref().unwrap_or_default()
                    ),
                ));
            }
            conn.execute(
                "UPDATE tickets SET deleted_at = ?1 WHERE id = ?2",
                params![stamp, id],
            )?;
            // TCK-0016: soft delete removes the search rows — deleted
            // tickets never match, structurally.
            super::fts::remove_ticket_rows_in_tx(conn, id)?;
            require_ticket(conn, id)
        })();
        self.finish_tx(result)
    }

    /// Restore: clears `deleted_at`, returning the ticket to its exact prior
    /// state (delete/restore never touch other columns). Not-deleted →
    /// Invalid (idempotent-error semantics).
    pub fn restore_ticket(&self, id: &str) -> Result<Ticket, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let old = require_ticket(conn, id)?;
            if old.deleted_at.is_none() {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!("ticket {id} is not deleted — nothing to restore"),
                ));
            }
            conn.execute(
                "UPDATE tickets SET deleted_at = NULL WHERE id = ?1",
                params![id],
            )?;
            // TCK-0016: restore reindexes (the rows were removed at delete
            // time; nothing else could have re-added them).
            super::fts::reindex_ticket_in_tx(conn, id)?;
            require_ticket(conn, id)
        })();
        self.finish_tx(result)
    }

    /// Hard-delete the ticket row and every dependent: comments, questions
    /// (their suggestions cascade via FK), `blocks`/`related` edges in both
    /// directions. The mirror directory removal is TCK-0010's seam — not
    /// here. Never frees the id number.
    pub fn purge_ticket(&self, id: &str) -> Result<PurgeReport, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            require_ticket(conn, id)?;
            let comments = conn.execute("DELETE FROM comments WHERE ticket = ?1", params![id])?;
            let suggestions: i64 = conn.query_row(
                "SELECT COUNT(*) FROM suggestions WHERE question IN \
                 (SELECT id FROM questions WHERE ticket = ?1)",
                params![id],
                |row| row.get(0),
            )?;
            let questions = conn.execute("DELETE FROM questions WHERE ticket = ?1", params![id])?;
            let links = conn.execute(
                "DELETE FROM blocks WHERE blocker = ?1 OR blocked = ?1",
                params![id],
            )? + conn
                .execute("DELETE FROM related WHERE a = ?1 OR b = ?1", params![id])?
                // TCK-0116: the parent edge on either side.
                + conn.execute(
                    "DELETE FROM parents WHERE child = ?1 OR parent = ?1",
                    params![id],
                )?;
            // Its mirror bookkeeping goes with the directory.
            conn.execute("DELETE FROM mirror_parents WHERE ticket = ?1", params![id])?;
            // TCK-0132: and its link/tombstone baseline.
            conn.execute("DELETE FROM mirror_lines WHERE ticket = ?1", params![id])?;
            // TCK-0086: the asset rows die with the ticket (their mirror
            // files go with the task directory in `mirror::purge_ticket`),
            // and so do their log, former names and aliases (TCK-5yyv).
            conn.execute(
                "DELETE FROM asset_aliases WHERE id IN (SELECT id FROM assets WHERE ticket = ?1)",
                params![id],
            )?;
            conn.execute("DELETE FROM asset_names WHERE ticket = ?1", params![id])?;
            conn.execute("DELETE FROM asset_events WHERE ticket = ?1", params![id])?;
            let assets = conn.execute("DELETE FROM assets WHERE ticket = ?1", params![id])?;
            // TCK-0131: the discussion log and its aliases go too (the
            // `discussion.jsonl` file goes with the directory).
            conn.execute(
                "DELETE FROM discussion_events WHERE ticket = ?1",
                params![id],
            )?;
            conn.execute(
                "DELETE FROM discussion_aliases WHERE ticket = ?1",
                params![id],
            )?;
            // TCK-218a: the key it was created with is free again.
            conn.execute("DELETE FROM ticket_keys WHERE ticket = ?1", params![id])?;
            // TCK-0016: the index rows die with the ticket.
            super::fts::remove_ticket_rows_in_tx(conn, id)?;
            conn.execute("DELETE FROM tickets WHERE id = ?1", params![id])?;
            Ok(PurgeReport {
                id: id.to_string(),
                comments,
                questions,
                suggestions: suggestions as usize,
                links,
                assets,
            })
        })();
        self.finish_tx(result)
    }

    /// Links of one ticket (derived inverse included). Read-only; the link
    /// CLI lands in TCK-0007 — `show` renders whatever exists.
    pub fn ticket_links(&self, id: &str) -> Result<TicketLinks, TicketError> {
        let conn = &self.conn;
        let mut stmt =
            conn.prepare("SELECT blocked FROM blocks WHERE blocker = ?1 ORDER BY blocked")?;
        let blocks = stmt
            .query_map([id], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stmt =
            conn.prepare("SELECT blocker FROM blocks WHERE blocked = ?1 ORDER BY blocker")?;
        let blocked_by = stmt
            .query_map([id], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stmt = conn.prepare(
            "SELECT CASE WHEN a = ?1 THEN b ELSE a END AS other FROM related \
             WHERE a = ?1 OR b = ?1 ORDER BY other",
        )?;
        let related = stmt
            .query_map([id], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let parent = super::parents::parent_of(conn, id)?;
        let mut stmt = conn.prepare(
            "SELECT p.child FROM parents p JOIN tickets t ON t.id = p.child \
             WHERE p.parent = ?1 ORDER BY t.created_at, t.id",
        )?;
        let children = stmt
            .query_map([id], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(TicketLinks {
            blocks,
            blocked_by,
            related,
            parent,
            children,
        })
    }

    /// Open-item counts for `show`: open comments (ignoring soft-deleted
    /// ones) and open questions, with their ids (id-ascending).
    pub fn ticket_counts(&self, id: &str) -> Result<TicketCounts, TicketError> {
        let conn = &self.conn;
        let open_comments: i64 = conn.query_row(
            "SELECT COUNT(*) FROM comments WHERE ticket = ?1 AND status = 'open' \
             AND deleted_at IS NULL",
            params![id],
            |row| row.get(0),
        )?;
        let open_questions: i64 = conn.query_row(
            "SELECT COUNT(*) FROM questions WHERE ticket = ?1 AND status = 'open'",
            params![id],
            |row| row.get(0),
        )?;
        let ids = |sql: &str| -> Result<Vec<String>, TicketError> {
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt
                .query_map(params![id], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        };
        Ok(TicketCounts {
            open_comments,
            open_questions,
            open_question_ids: ids(
                "SELECT id FROM questions WHERE ticket = ?1 AND status = 'open' \
                 ORDER BY date, created_n, id",
            )?,
            open_blocking_question_ids: ids(
                "SELECT id FROM questions WHERE ticket = ?1 AND status = 'open' \
                 AND blocking = 1 ORDER BY date, created_n, id",
            )?,
            open_clarify_question_ids: ids(
                "SELECT id FROM questions WHERE ticket = ?1 AND status = 'open' \
                 AND clarify_at IS NOT NULL ORDER BY date, created_n, id",
            )?,
            open_comment_ids: ids(
                "SELECT id FROM comments WHERE ticket = ?1 AND status = 'open' \
                 AND deleted_at IS NULL ORDER BY created_at, created_n, id",
            )?,
        })
    }

    /// List tickets matching `filter`, in `filter.order` — creation order
    /// (`created_at, id`) by default, the only order `ticket list` uses since TCK-0080
    /// removed the priority sort (the board's per-column order is
    /// `card_rank`, consumed by the SPA and each `ticket.md` `rank:`; the
    /// API's closed-scoped lists ask for [`TicketOrder::ClosedRecent`],
    /// TCK-0092). The default deleted-visibility
    /// excludes tombstones — the surface TCK-0009's `list [--all]` consumes.
    pub fn list_tickets(&self, filter: &TicketFilter) -> Result<Vec<Ticket>, TicketError> {
        const TICKET_COLUMNS: &str =
            "id, num, title, status, theme, release, card_rank, created_at, \
             modified_at, closed_at, status_changed_at, status_history, assignee, claimed_at, lease_ttl, lease_expires_at, desc_hash, spec_hash, report_hash, revision, \
             description, spec, report, deleted_at, \
             (SELECT old_id FROM ticket_aliases WHERE ticket_aliases.new_id = tickets.id) AS was";
        let (clauses, mut values) = filter_clauses(filter);
        let mut sql = format!("SELECT {TICKET_COLUMNS} FROM tickets");
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }
        sql.push_str(filter.order.sql());
        if let Some(limit) = filter.limit {
            values.push(SqlValue::from(limit as i64));
            sql.push_str(&format!(" LIMIT ?{}", values.len()));
        }

        let conn = &self.conn;
        let mut stmt = conn.prepare(&sql)?;
        let tickets = stmt
            .query_map(rusqlite::params_from_iter(values.iter()), map_ticket)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(tickets)
    }

    /// [`Store::list_tickets`] plus each row's total link count (blocks +
    /// derived blocked-by + related) — the `Rel` column of `ticket list` —
    /// and the board-badge counts (TCK-0097: open questions, total and
    /// open blockers; see [`ListedTicket`]). One query, no per-row
    /// round-trips: the link counts are scalar subqueries, the badge counts
    /// LEFT JOIN two pre-grouped aggregates (TCK-0097 — `questions.ticket`
    /// and `blocks.blocked` carry no index, and a correlated per-row scan
    /// runs for every filtered row BEFORE the sort cuts the window, which
    /// put `list` at ~600 ms on the 10k perf fixture).
    pub fn list_tickets_with_counts(
        &self,
        filter: &TicketFilter,
    ) -> Result<Vec<ListedTicket>, TicketError> {
        const TICKET_COLUMNS: &str =
            "id, num, title, status, theme, release, card_rank, created_at, \
             modified_at, closed_at, status_changed_at, status_history, assignee, claimed_at, lease_ttl, lease_expires_at, desc_hash, spec_hash, report_hash, revision, \
             description, spec, report, deleted_at, \
             (SELECT old_id FROM ticket_aliases WHERE ticket_aliases.new_id = tickets.id) AS was";
        let (clauses, mut values) = filter_clauses(filter);
        // TCK-0122 two-phase shape: the `page` CTE picks the window's ids
        // in `filter.order` (cheap — ticket columns only), and the counts
        // below run for those rows alone. Without it, any order that is not
        // an index walk (the board order's CASE) makes SQLite evaluate every
        // scalar subquery for EVERY filtered row before the sort cuts the
        // window (~850 ms on the 10k perf fixture).
        let order = filter.order.sql();
        let mut page = format!(
            "SELECT tickets.id AS page_id, ROW_NUMBER() OVER ({}) AS page_rn FROM tickets",
            order.trim_start()
        );
        if !clauses.is_empty() {
            page.push_str(" WHERE ");
            page.push_str(&clauses.join(" AND "));
        }
        page.push_str(order);
        if let Some(limit) = filter.limit {
            values.push(SqlValue::from(limit as i64));
            page.push_str(&format!(" LIMIT ?{}", values.len()));
        }
        let sql = format!(
            "WITH page AS ({page}) \
             SELECT {TICKET_COLUMNS}, \
             (SELECT COUNT(*) FROM blocks WHERE blocker = tickets.id) \
             + (SELECT COUNT(*) FROM blocks WHERE blocked = tickets.id) \
             + (SELECT COUNT(*) FROM related WHERE a = tickets.id OR b = tickets.id) \
             + (pa.parent IS NOT NULL) + COALESCE(ch.edges, 0) \
             AS rel_count, \
             COALESCE(oq.n, 0) AS open_questions, \
             COALESCE(bk.total, 0) AS total_blockers, \
             COALESCE(bk.open_n, 0) AS open_blockers, \
             pa.parent AS parent, \
             COALESCE(ch.open_n, 0) AS children_open, \
             COALESCE(ch.live, 0) AS children_total, \
             COALESCE(ch.top_open, 0) AS children_top_open, \
             COALESCE(ch.done_n, 0) AS children_done, \
             CASE WHEN tickets.deleted_at IS NULL \
              AND tickets.status IN ('idea','backlog','todo','doing') THEN \
              (SELECT COUNT(*) FROM tickets t2 WHERE t2.deleted_at IS NULL \
               AND t2.status = tickets.status AND (t2.card_rank < tickets.card_rank \
               OR (t2.card_rank IS tickets.card_rank \
               AND (t2.created_at, t2.id) <= (tickets.created_at, tickets.id)))) \
             END AS board_position \
             FROM page JOIN tickets ON tickets.id = page.page_id \
             LEFT JOIN parents pa ON pa.child = tickets.id \
             LEFT JOIN (SELECT p.parent, COUNT(*) AS edges, \
              SUM(t.deleted_at IS NULL) AS live, \
              SUM(t.deleted_at IS NULL AND t.status IN ('idea','backlog','todo','doing')) \
              AS open_n, \
              MAX(CASE WHEN t.deleted_at IS NOT NULL THEN 0 \
               WHEN t.status = 'idea' THEN 1 WHEN t.status = 'backlog' THEN 2 \
               WHEN t.status = 'todo' THEN 3 WHEN t.status = 'doing' THEN 4 ELSE 0 END) \
              AS top_open, \
              SUM(t.deleted_at IS NULL AND t.status = 'done') AS done_n \
              FROM parents p JOIN tickets t ON t.id = p.child \
              GROUP BY p.parent) ch ON ch.parent = tickets.id \
             LEFT JOIN (SELECT ticket, COUNT(*) AS n FROM questions \
              WHERE status = 'open' GROUP BY ticket) oq ON oq.ticket = tickets.id \
             LEFT JOIN (SELECT b.blocked, COUNT(*) AS total, \
              SUM(t.deleted_at IS NULL AND t.status IN ('idea','backlog','todo','doing')) \
              AS open_n FROM blocks b JOIN tickets t ON t.id = b.blocker \
              GROUP BY b.blocked) bk ON bk.blocked = tickets.id \
             ORDER BY page.page_rn"
        );

        let conn = &self.conn;
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(values.iter()), |row| {
                Ok(ListedTicket {
                    ticket: map_ticket(row)?,
                    links: row.get("rel_count")?,
                    open_questions: row.get("open_questions")?,
                    total_blockers: row.get("total_blockers")?,
                    open_blockers: row.get("open_blockers")?,
                    parent: row.get("parent")?,
                    children_open: row.get("children_open")?,
                    children_total: row.get("children_total")?,
                    suggested_status: super::parents::suggested_from_counts(
                        row.get("children_total")?,
                        row.get("children_top_open")?,
                        row.get("children_done")?,
                    ),
                    board_position: row.get("board_position")?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// How many tickets match `filter` **ignoring `filter.limit`** — the
    /// total behind `ticket list`'s truncation hint (`…(50 of 137 …)`).
    pub fn count_tickets(&self, filter: &TicketFilter) -> Result<usize, TicketError> {
        let (clauses, values) = filter_clauses(filter);
        let mut sql = String::from("SELECT COUNT(*) FROM tickets");
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }
        let count: i64 =
            self.conn
                .query_row(&sql, rusqlite::params_from_iter(values.iter()), |row| {
                    row.get(0)
                })?;
        Ok(count as usize)
    }

    /// The open columns in canonical board order (TCK-0080): SPEC §4.1
    /// status order, each column rank-ordered (`(created_at, id)` breaking ties and
    /// ordering any rank-free rows) — `order set`'s before/after view and
    /// the `_board.md` retirement's clean check (TCK-0133).
    pub fn board_sections(&self) -> Result<Vec<(String, Vec<String>)>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT status, id FROM tickets WHERE deleted_at IS NULL \
             AND status IN ('idea','backlog','todo','doing') \
             ORDER BY CASE status WHEN 'idea' THEN 0 WHEN 'backlog' THEN 1 WHEN 'todo' THEN 2 \
             ELSE 3 END, card_rank, created_at, id",
        )?;
        let rows = stmt
            .query_map((), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut sections: Vec<(String, Vec<String>)> = ["idea", "backlog", "todo", "doing"]
            .iter()
            .map(|status| ((*status).to_string(), Vec::new()))
            .collect();
        for (status, id) in rows {
            if let Some((_, ids)) = sections.iter_mut().find(|(name, _)| *name == status) {
                ids.push(id);
            }
        }
        Ok(sections)
    }

    /// Apply a declared column order (`ticket order <status> set`,
    /// TCK-0122): each section's listed ids go first, in listed order, and
    /// every in-column ticket the listing omits keeps its relative order
    /// after them. Returns the ids whose rank changed. The caller validates
    /// every listed id (exists, live, in this section's status) BEFORE
    /// calling; a mismatch here is the Invalid backstop. One `BEGIN
    /// IMMEDIATE` for the whole apply.
    ///
    /// TCK-0133: each changed rank rewrites that ticket's `ticket.md`, so
    /// the apply re-keys as few cards as it can: the unlisted cards keep
    /// their keys, the listed cards whose keys already run in listed order
    /// below the first unlisted card keep theirs
    /// ([`rank::keep_increasing`]), and the rest take [`rank::fill`] keys
    /// between their kept neighbours. Only when a gap cannot fit (or a
    /// card carries no valid key) does the whole column re-space.
    pub fn apply_board_order(
        &self,
        sections: &[(String, Vec<String>)],
    ) -> Result<Vec<String>, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let mut changed = Vec::new();
            let now = now_utc();
            for (status, listed) in sections {
                let current = column_order(conn, status)?;
                for id in listed {
                    let in_column = current.iter().any(|(existing, _)| existing == id);
                    if !in_column {
                        return Err(TicketError::new(
                            ErrorKind::Invalid,
                            format!(
                                "{id} is listed under {status:?}, but it is not an open card \
                                 of that column"
                            ),
                        ));
                    }
                }
                let listed_set: std::collections::HashSet<&str> =
                    listed.iter().map(String::as_str).collect();
                let value_of = |id: &str| -> Option<i64> {
                    current
                        .iter()
                        .find(|(existing, _)| existing == id)
                        .and_then(|(_, rank)| rank::parse(rank.as_deref()))
                };
                let assigned = plan_listed_keys(&current, listed, &listed_set, &value_of);
                let updates: Vec<(String, String)> = match assigned {
                    Some(updates) => updates,
                    None => {
                        // The fallback: re-space the whole column in its
                        // final order (listed first, then the rest).
                        let mut order: Vec<String> = listed.clone();
                        for (id, _) in &current {
                            if !listed_set.contains(id.as_str()) {
                                order.push(id.clone());
                            }
                        }
                        order
                            .into_iter()
                            .zip(rank::respace(current.len()))
                            .filter(|(id, key)| {
                                current
                                    .iter()
                                    .find(|(existing, _)| existing == id)
                                    .and_then(|(_, rank)| rank.as_deref())
                                    != Some(key.as_str())
                            })
                            .collect()
                    }
                };
                for (id, key) in updates {
                    // Like every other write: modified_at bumps
                    // (strictly monotonic) — deliberately not the
                    // revision, which never covers ordering.
                    let modified: String = conn.query_row(
                        "SELECT modified_at FROM tickets WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )?;
                    conn.execute(
                        "UPDATE tickets SET card_rank = ?1, modified_at = ?2 WHERE id = ?3",
                        params![key, monotonic_after(&modified, &now), id],
                    )?;
                    changed.push(id);
                }
            }
            Ok(changed)
        })();
        self.finish_tx(result)
    }
}

/// The minimal re-key for [`Store::apply_board_order`] (TCK-0133): the
/// `(id, new key)` pairs that put `listed` first, in order, above the
/// first unlisted card, touching no unlisted card. `None` when the column
/// carries an invalid key or a gap cannot fit (the caller re-spaces).
fn plan_listed_keys(
    current: &[(String, Option<String>)],
    listed: &[String],
    listed_set: &std::collections::HashSet<&str>,
    value_of: &dyn Fn(&str) -> Option<i64>,
) -> Option<Vec<(String, String)>> {
    if current
        .iter()
        .any(|(_, rank)| rank::parse(rank.as_deref()).is_none())
    {
        return None;
    }
    // The first unlisted card in column order bounds every listed key.
    let ceiling = current
        .iter()
        .find(|(id, _)| !listed_set.contains(id.as_str()))
        .and_then(|(_, rank)| rank::parse(rank.as_deref()));
    let values: Vec<Option<i64>> = listed
        .iter()
        .map(|id| value_of(id).filter(|value| ceiling.is_none_or(|ceiling| *value < ceiling)))
        .collect();
    let keep = rank::keep_increasing(&values);
    let mut updates = Vec::new();
    let mut lo = 0i64;
    let mut run: Vec<&String> = Vec::new();
    for (index, id) in listed.iter().enumerate() {
        if keep[index] {
            let hi = values[index]?;
            let keys = rank::fill(lo, Some(hi), run.len())?;
            for (id, value) in run.drain(..).zip(keys) {
                updates.push((id.clone(), rank::key(value)));
            }
            lo = hi;
        } else {
            run.push(id);
        }
    }
    let count = run.len();
    for (id, value) in run.into_iter().zip(rank::fill(lo, ceiling, count)?) {
        updates.push((id.clone(), rank::key(value)));
    }
    Some(updates)
}

// --- transaction bodies ------------------------------------------------------

/// Draw one hash id for `shortcode` by the TCK-0128 allocation rules,
/// inside the caller's transaction: `suffix_len(rows + 1)` letters of a
/// 64-bit draw (TCK-xm9z); a draw is rejected (and redrawn) when the id is
/// already a row, an alias or its target, or when `vacant` answers Conflict
/// (a `<ID>-*` directory exists). Every [`ID_DRAW_WIDEN_EVERY`] rejects add
/// one letter; after [`ID_DRAW_ATTEMPTS`] draws the allocation fails with a
/// Conflict.
fn draw_ticket_id(
    conn: &Connection,
    shortcode: &str,
    vacant: &dyn Fn(&str) -> Result<(), TicketError>,
    draw: &dyn Fn() -> Result<u64, TicketError>,
) -> Result<String, TicketError> {
    let rows: i64 = conn.query_row("SELECT COUNT(*) FROM tickets", (), |row| row.get(0))?;
    let mut len = crate::ids::suffix_len(rows.max(0) as u64 + 1, crate::ids::LETTERS);
    let mut rejects = 0usize;
    for _ in 0..ID_DRAW_ATTEMPTS {
        let suffix = crate::ids::draw_letters(draw()?, len);
        let id = format!("{shortcode}-{suffix}");
        let taken: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tickets WHERE id = ?1) \
             OR EXISTS(SELECT 1 FROM ticket_aliases WHERE new_id = ?1 OR old_id = ?1)",
            params![id],
            |row| row.get(0),
        )?;
        let free = !taken
            && match vacant(&id) {
                Ok(()) => true,
                Err(err) if err.kind == ErrorKind::Conflict => false,
                Err(err) => return Err(err),
            };
        if free {
            return Ok(id);
        }
        rejects += 1;
        if rejects.is_multiple_of(ID_DRAW_WIDEN_EVERY) {
            len += 1;
        }
    }
    Err(TicketError::new(
        ErrorKind::Conflict,
        format!(
            "could not allocate a free {shortcode} ticket id after {ID_DRAW_ATTEMPTS} draws — \
             every draw collided with an existing ticket or directory; retry"
        ),
    ))
}

/// Seed + increment the local `ticket` sequence (TCK-0128: `num` is a
/// per-clone insertion sequence, no longer the id's number), inside the
/// caller's transaction.
fn next_local_num(conn: &Connection) -> Result<i64, TicketError> {
    conn.execute(
        "INSERT INTO counters(name, value) VALUES ('ticket', 0) ON CONFLICT DO NOTHING",
        (),
    )?;
    Ok(conn.query_row(
        "UPDATE counters SET value = value + 1 WHERE name = 'ticket' RETURNING value",
        (),
        |row| row.get(0),
    )?)
}

/// The allocation+insert pair, inside the caller's `BEGIN IMMEDIATE`:
/// draw the hash id ([`draw_ticket_id`]), take the next local `num`, then
/// INSERT — one transaction, so a failed INSERT rolls the sequence back.
fn create_ticket_tx(
    conn: &Connection,
    shortcode: &str,
    input: NewTicket,
    documents: NewDocuments,
    actor: Option<String>,
    vacant: &dyn Fn(&str) -> Result<(), TicketError>,
    draw: &dyn Fn() -> Result<u64, TicketError>,
) -> Result<Ticket, TicketError> {
    let now = now_utc();
    if let Some(theme) = &input.theme {
        validate_theme(conn, theme)?;
    }
    let id = draw_ticket_id(conn, shortcode, vacant, draw)?;
    let num = next_local_num(conn)?;
    let closed_at = input.status.is_closed().then(|| now.to_string());
    // The board seed (TCK-0080): an open-status creation appends to its
    // column's tail (TCK-0133: `tail + step`, no longer the `num`-derived
    // key — `num` is a local sequence since TCK-0128). Closed-status
    // creations stay rank-free (q-000019).
    // Hashes via the single write-path helper (TCK-0005), which also
    // canonicalizes the documents (empty ones without a template).
    let mut draft = Ticket {
        id: id.clone(),
        was: None,
        num,
        title: input.title,
        status: input.status.as_str().to_string(),
        theme: input.theme,
        release: input.release,
        card_rank: if input.status.is_closed() {
            None
        } else {
            Some(append_rank(conn, input.status.as_str())?)
        },
        created_at: now.to_string(),
        modified_at: now.to_string(),
        closed_at: closed_at.clone(),
        status_changed_at: now.to_string(),
        // TCK-0118: creation is the first entry (TCK-0137: its actor is
        // the creator — no separate field).
        status_history: vec![StatusEntry {
            status: input.status.as_str().to_string(),
            at: now.to_string(),
            actor,
        }],
        desc_hash: String::new(),
        spec_hash: String::new(),
        report_hash: String::new(),
        revision: String::new(),
        assignee: None,
        claimed_at: None,
        lease: None,
        description: documents.description,
        spec: documents.spec,
        report: String::new(),
        deleted_at: None,
    };
    recompute_hashes(&mut draft);
    conn.execute(
        "INSERT INTO tickets (id, num, title, status, theme, release, card_rank, created_at, \
         modified_at, closed_at, status_changed_at, status_history, desc_hash, spec_hash, \
         revision, description, spec, report, report_hash, deleted_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?8, ?15, ?10, ?11, ?12, ?13, ?14, ?16, \
         ?17, NULL)",
        params![
            draft.id,
            draft.num,
            draft.title,
            draft.status,
            draft.theme,
            draft.release,
            draft.card_rank,
            now,
            closed_at,
            draft.desc_hash,
            draft.spec_hash,
            draft.revision,
            draft.description,
            draft.spec,
            encode_status_history(&draft.status_history),
            draft.report,
            draft.report_hash
        ],
    )?;
    // TCK-0016: the new ticket enters the search index in this same
    // transaction.
    super::fts::reindex_ticket_in_tx(conn, &id)?;
    require_ticket(conn, &id)
}

/// The adoption INSERT, inside the caller's `BEGIN IMMEDIATE` (TCK-0017).
/// Mirrors [`create_ticket_tx`] step for step — theme validation, hash
/// computation, FTS indexing — with identity taken from the input instead
/// of allocated, and the counter floored instead of incremented.
fn adopt_ticket_tx(conn: &Connection, input: AdoptTicket) -> Result<Ticket, TicketError> {
    if let Some(theme) = &input.theme {
        validate_theme(conn, theme)?;
    }
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tickets WHERE id = ?1)",
        params![input.id],
        |row| row.get(0),
    )?;
    if exists {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "ticket id {} already exists — adoption never reuses or overwrites a live id",
                input.id
            ),
        ));
    }
    if let Some(old) = &input.was {
        super::aliases::record_alias_tx(conn, old, &input.id)?;
    }
    // TCK-0128: `num` is the local insertion sequence, never the id's.
    let num = next_local_num(conn)?;
    // Hashes via the single write-path helper (TCK-0005); documents arrive
    // already canonicalized from the parser, and recompute_hashes is
    // idempotent over canonical input. The board seed (TCK-0133): an open
    // adoption keeps the file's `rank:` (a fresh clone restores the column
    // order from the files alone); without one it appends to the column
    // tail like [`create_ticket_tx`].
    let mut draft = Ticket {
        id: input.id.clone(),
        was: None,
        num,
        title: input.title,
        status: input.status.as_str().to_string(),
        theme: input.theme,
        release: input.release,
        card_rank: if input.status.is_closed() {
            None
        } else if input.deleted_at.is_some() {
            // TCK-0132: a tombstone keeps the file's rank verbatim (soft
            // delete keeps `card_rank`); it never joins a column tail.
            input.card_rank
        } else {
            match input.card_rank {
                Some(key) => Some(key),
                None => Some(append_rank(conn, input.status.as_str())?),
            }
        },
        created_at: input.created_at,
        modified_at: input.modified_at,
        closed_at: input.closed_at,
        // TCK-6whs: the file has no claim stamp; entering the status is the
        // closest one.
        claimed_at: input
            .assignee
            .as_ref()
            .map(|_| input.status_changed_at.clone()),
        status_changed_at: input.status_changed_at,
        status_history: input.status_history,
        desc_hash: String::new(),
        spec_hash: String::new(),
        report_hash: String::new(),
        revision: String::new(),
        lease: None,
        assignee: input.assignee,
        description: input.description,
        spec: input.spec,
        report: input.report,
        deleted_at: input.deleted_at,
    };
    recompute_hashes(&mut draft);
    conn.execute(
        "INSERT INTO tickets (id, num, title, status, theme, release, card_rank, created_at, \
         modified_at, closed_at, status_changed_at, status_history, desc_hash, spec_hash, \
         revision, description, spec, deleted_at, assignee, claimed_at, report, report_hash) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?17, ?12, ?13, ?14, ?15, ?16, ?18, \
         ?19, ?20, ?21, ?22)",
        params![
            draft.id,
            draft.num,
            draft.title,
            draft.status,
            draft.theme,
            draft.release,
            draft.card_rank,
            draft.created_at,
            draft.modified_at,
            draft.closed_at,
            draft.status_changed_at,
            draft.desc_hash,
            draft.spec_hash,
            draft.revision,
            draft.description,
            draft.spec,
            encode_status_history(&draft.status_history),
            draft.deleted_at,
            draft.assignee,
            draft.claimed_at,
            draft.report,
            draft.report_hash
        ],
    )?;
    // TCK-0016: adopted tickets are searchable immediately — the index row
    // lands in the same transaction, through the same helper as every
    // other write path (no fixture-bypass raw inserts). TCK-0132: a
    // tombstone adopts unindexed (soft delete removes the search rows).
    if draft.deleted_at.is_none() {
        super::fts::reindex_ticket_in_tx(conn, &draft.id)?;
    }
    require_ticket(conn, &draft.id)
}

/// [`update_ticket_tx`] plus the patch's reason note (TCK-s19b).
fn reasoned_update_tx(
    conn: &Connection,
    id: &str,
    patch: &TicketPatch,
    actor: Option<&str>,
    rekeyed: &mut Vec<String>,
) -> Result<(Ticket, Ticket), TicketError> {
    let (old, new) = update_ticket_tx(conn, id, patch, None, None, actor, rekeyed)?;
    let Some(reason) = &patch.reason else {
        return Ok((old, new));
    };
    let new = super::status_notes::append_tx(conn, &old, new, reason, actor)?;
    Ok((old, new))
}

/// The patch application, inside the caller's `BEGIN IMMEDIATE`. The one
/// place an assignee changes, so also where `claimed_at` follows it and the
/// lease ends (TCK-6whs).
fn update_ticket_tx(
    conn: &Connection,
    id: &str,
    patch: &TicketPatch,
    status_stamp: Option<&str>,
    history_override: Option<&[StatusEntry]>,
    actor: Option<&str>,
    rekeyed: &mut Vec<String>,
) -> Result<(Ticket, Ticket), TicketError> {
    let old = require_ticket(conn, id)?;
    if old.deleted_at.is_some() {
        return Err(deleted_mutation_error(id, &old));
    }
    // TCK-0137: the stale-write check — inside the write lock, before
    // anything is decided, so a stale writer changes nothing.
    if let Some(expected) = &patch.expect_revision {
        if old.revision != *expected {
            return Err(stale_revision_error(id, expected, &old.revision));
        }
    }
    // TCK-0137: the compare-and-set guard, read under the write lock (the
    // guarded UPDATE below re-states it; its rows-affected count is the
    // authoritative verdict). Checked before the no-op test: a strict
    // claim of a ticket the claimer already holds still loses.
    if let Some(expected) = &patch.expect_assignee {
        if old.assignee != *expected {
            return Err(claimed_error(
                id,
                old.assignee.as_deref(),
                expected.as_deref(),
            ));
        }
    }
    let assignee = match &patch.assignee {
        Some(value) => value.clone(),
        None => old.assignee.clone(),
    };

    let title = patch.title.clone().unwrap_or_else(|| old.title.clone());
    let old_status = TicketStatus::parse(&old.status);
    let new_status = patch.status.or(old_status);
    // A stored status always parses (schema CHECK); the raw fallback only
    // covers a hand-edited database, where re-writing it back unchanged is
    // the least surprising behavior.
    let status = new_status
        .map(|s| s.as_str().to_string())
        .unwrap_or_else(|| old.status.clone());
    let theme = match &patch.theme {
        Some(value) => value.clone(),
        None => old.theme.clone(),
    };
    let release = patch.release.unwrap_or(old.release);

    // Board-order resolution (TCK-0080). A status change into an open
    // column moves the card (append by default — q-000017: "priority 1 in
    // the backlog defaults to (N in todo)+1 when moved to todo"); a
    // position with no status change reorders within the current column; a
    // status change into a Closed column drops the rank entirely
    // (q-000019: closed carries no order). A move that does not change the
    // status and carries no position is the historical no-op — the card
    // keeps its place. Position targets are validated against the TARGET
    // column when both are given.
    let status_changed = patch.status.is_some() && patch.status != old_status;
    // `Some(value)` = the patch decided the rank (an explicit drop is
    // `Some(None)`); `None` = untouched, keep `old.card_rank`.
    let rank_resolution: Option<Option<String>> = if let Some(position) = patch.position.as_ref() {
        // Position: meaningful only against an open column.
        match patch.status.or(old_status) {
            Some(column) if !column.is_closed() => {
                if let Some(target_id) = position_target_id(position) {
                    let target_status = require_ticket(conn, target_id)?.status;
                    if target_status != column.as_str() {
                        return Err(TicketError::new(
                            ErrorKind::Invalid,
                            format!(
                                "position target {target_id} is in column {target_status:?}, \
                                 not {goal:?} — a position names a card of the ticket's own \
                                 (target) column",
                                goal = column.as_str()
                            ),
                        ));
                    }
                }
                Some(Some(rank_for_position(
                    conn,
                    column.as_str(),
                    position,
                    &old.id,
                    rekeyed,
                )?))
            }
            _ => {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    "position is meaningless for a Closed status — closed columns carry no \
                     order (q-000019)",
                ))
            }
        }
    } else if status_changed {
        match patch.status {
            // A move into an open column appends to its bottom (the
            // q-000017 default; a positioned move goes through the
            // position arm above).
            Some(new_status) if !new_status.is_closed() => Some(Some(rank_for_position(
                conn,
                new_status.as_str(),
                &BoardPosition::Bottom,
                &old.id,
                rekeyed,
            )?)),
            // Into a Closed column: the rank drops (q-000019).
            Some(_) => Some(None),
            None => None,
        }
    } else {
        None
    };
    let card_rank = match rank_resolution {
        Some(value) => value,
        None => old.card_rank.clone(),
    };

    // Only write (and bump modified_at) when something actually differs;
    // a repeated value inside a patch is a no-op for that column. A rank
    // change alone (a same-column drag) is a real mutation: it bumps
    // `modified_at` and the ticket.md `rank:` line (TCK-0133), but never
    // the revision — ordering is not revision-covered (see hashes.rs).
    let rank_changed = card_rank != old.card_rank;
    let fields_changed = title != old.title
        || status_changed
        || (patch.theme.is_some() && theme != old.theme)
        || (patch.release.is_some() && release != old.release)
        || assignee != old.assignee
        || rank_changed;
    let history_changed =
        history_override.is_some_and(|history| history != old.status_history.as_slice());
    if !fields_changed && !history_changed {
        return Ok((old.clone(), old));
    }

    // TCK-0118: an imported history that changes nothing else (the git
    // seed, a backdated hand edit) is a record of PAST moves, not an edit
    // of the ticket — `modified_at` keeps its value, so a seeding pass
    // never reads as "every ticket updated just now".
    let modified_at = if fields_changed {
        monotonic_after(&old.modified_at, &now_utc())
    } else {
        old.modified_at.clone()
    };
    // TCK-0108: entering a status — any status change, closed→closed
    // included — stamps when it happened; everything else keeps the stamp.
    // An import carries the file's stamp (the move's time in the clone
    // that made it); every other path stamps now, like closed_at.
    let mut status_changed_at = if status_changed {
        status_stamp.map_or_else(|| modified_at.clone(), str::to_string)
    } else {
        old.status_changed_at.clone()
    };
    // TCK-0118: the status history. An imported history replaces it whole
    // (its last entry must be the resulting status, and the stamp follows
    // it); otherwise a status change appends one entry — seeding a legacy
    // (empty) history first with the status being left, at the moment it
    // was entered, so the first recorded move keeps what was known.
    let status_history = match history_override {
        Some(history) => {
            let Some(last) = history.last() else {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    "an imported history must not be empty",
                ));
            };
            if last.status != status {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "history's last entry ({}) does not match status: {status} — the \
                         list must end with the ticket's current status",
                        last.token()
                    ),
                ));
            }
            status_changed_at = last.at.clone();
            history.to_vec()
        }
        None if status_changed => {
            let mut history = old.status_history.clone();
            if history.is_empty() {
                history.push(StatusEntry::new(&old.status, &old.status_changed_at));
            }
            // TCK-0137: the move records who made it.
            history.push(StatusEntry {
                status: status.clone(),
                at: status_changed_at.clone(),
                actor: actor.map(str::to_string),
            });
            history
        }
        None => old.status_history.clone(),
    };
    // Closed semantics (SPEC §4.1 + TCK-0004 spec): entering Closed sets
    // closed_at (a closed→closed transition — e.g. canceled→done — refreshes
    // it); any transition out clears it; an unchanged closed status keeps
    // the existing timestamp. TCK-j36d: the value is the entering stamp —
    // the resolved `status_changed_at` (an import's file stamp or replaced
    // history's last entry; `modified_at` on every other path) — never the
    // import time, so two clones applying the same move agree byte-for-byte.
    let new_closed = new_status.is_some_and(TicketStatus::is_closed);
    let closed_at = if new_closed {
        if status_changed || history_override.is_some() || old.closed_at.is_none() {
            Some(status_changed_at.clone())
        } else {
            old.closed_at.clone()
        }
    } else {
        None
    };

    // TCK-6whs: held since the change that set the holder; the lease ends
    // with the holder and with the ticket leaving doing.
    let assignee_changed = assignee != old.assignee;
    let claimed_at = if assignee_changed {
        assignee.as_ref().map(|_| {
            if status_changed {
                status_changed_at.clone()
            } else {
                modified_at.clone()
            }
        })
    } else {
        old.claimed_at.clone()
    };
    let lease = old
        .lease
        .clone()
        .filter(|_| !assignee_changed && status == TicketStatus::Doing.as_str());

    // Metadata changed → the revision changes; the document hashes are
    // recomputed by the same helper and reproduce their previous values
    // deterministically (content untouched). Writing all three columns also
    // self-heals pre-TCK-0005 sentinel rows on their first write. The
    // content columns themselves are NOT rewritten here — update is a
    // metadata mutation, and write paths that set documents
    // (`set_ticket_description`, later `spec set`) own canonical storage.
    let mut next = old.clone();
    next.title = title;
    next.status = status;
    next.theme = theme;
    next.release = release;
    next.card_rank = card_rank;
    next.modified_at = modified_at;
    next.closed_at = closed_at;
    next.status_changed_at = status_changed_at;
    next.status_history = status_history;
    next.assignee = assignee;
    next.claimed_at = claimed_at;
    next.lease = lease;
    recompute_hashes(&mut next);
    // TCK-0137: with a compare-and-set guard the UPDATE carries it, and the
    // rows-affected count decides (0 = lost: the caller's transaction rolls
    // back on the Conflict).
    let guard = patch.expect_assignee.as_ref();
    let sql = format!(
        "UPDATE tickets SET title = ?1, status = ?2, theme = ?3, release = ?4, card_rank = ?5, \
         modified_at = ?6, closed_at = ?7, desc_hash = ?8, spec_hash = ?9, revision = ?10, \
         status_changed_at = ?12, status_history = ?13, assignee = ?14, claimed_at = ?15, \
         lease_ttl = ?16, lease_expires_at = ?17, report_hash = ?18 WHERE id = ?11{}",
        if guard.is_some() {
            " AND assignee IS ?19"
        } else {
            ""
        }
    );
    let mut values: Vec<SqlValue> = vec![
        next.title.clone().into(),
        next.status.clone().into(),
        next.theme.clone().into(),
        next.release.into(),
        next.card_rank.clone().into(),
        next.modified_at.clone().into(),
        next.closed_at.clone().into(),
        next.desc_hash.clone().into(),
        next.spec_hash.clone().into(),
        next.revision.clone().into(),
        id.to_string().into(),
        next.status_changed_at.clone().into(),
        encode_status_history(&next.status_history).into(),
        next.assignee.clone().into(),
        next.claimed_at.clone().into(),
        next.lease.as_ref().map(|lease| lease.ttl).into(),
        next.lease
            .as_ref()
            .map(|lease| lease.expires_at.clone())
            .into(),
        next.report_hash.clone().into(),
    ];
    if let Some(expected) = guard {
        values.push(expected.clone().into());
    }
    let affected = conn.execute(&sql, rusqlite::params_from_iter(values.iter()))?;
    if affected == 0 {
        let current = require_ticket(conn, id)?;
        return Err(claimed_error(
            id,
            current.assignee.as_deref(),
            guard.and_then(|value| value.as_deref()),
        ));
    }
    // TCK-0016: blanket reindex on every applied patch (title is the only
    // searchable field `update` touches; reindexing regardless keeps the
    // index ≡ content invariant trivially and is idempotent).
    super::fts::reindex_ticket_in_tx(conn, id)?;
    let new = require_ticket(conn, id)?;
    Ok((old, new))
}

/// Fetch a ticket inside a transaction, mapping absence to NotFound.
/// (Shared with the links module — TCK-0007.)
pub(super) fn require_ticket(conn: &Connection, id: &str) -> Result<Ticket, TicketError> {
    conn.query_row(
        "SELECT id, num, title, status, theme, release, card_rank, created_at, modified_at, \
         closed_at, status_changed_at, status_history, assignee, claimed_at, lease_ttl, lease_expires_at, desc_hash, spec_hash, report_hash, revision, description, spec, report, \
         deleted_at, (SELECT old_id FROM ticket_aliases WHERE ticket_aliases.new_id = tickets.id) \
         AS was FROM tickets WHERE id = ?1",
        params![id],
        map_ticket,
    )
    .map_err(|err| match err {
        rusqlite::Error::QueryReturnedNoRows => TicketError::new(
            ErrorKind::NotFound,
            format!("ticket {id} not found — check the id, or run `ticket list`"),
        ),
        other => other.into(),
    })
}

impl Store {
    /// COMMIT on Ok, best-effort ROLLBACK on Err (shared transaction
    /// epilogue; the same shape `next_id` already uses). TCK-5cra: the
    /// committing transaction also carries the pre-flight's deferred
    /// `mirror_meta` bookkeeping, and the queue is cleared only once that
    /// COMMIT landed. A rollback keeps it: an import that fails on purpose
    /// (and becomes a conflict) must not undo the pre-flight's decisions —
    /// a lifted pause would come back for the rest of the command. The
    /// queue's lifetime is the command (one CLI process, one server
    /// request, one watcher tick), never longer.
    pub(super) fn finish_tx<T>(&self, result: Result<T, TicketError>) -> Result<T, TicketError> {
        let conn = &self.conn;
        match result.and_then(|value| self.flush_pending_meta_in_tx().map(|()| value)) {
            Ok(value) => {
                conn.execute("COMMIT", ())?;
                self.pending_meta.borrow_mut().clear();
                Ok(value)
            }
            Err(err) => {
                let _ = conn.execute("ROLLBACK", ());
                Err(err)
            }
        }
    }
}

// --- validation --------------------------------------------------------------

/// The pre-transaction validations of a patch: title shape, theme
/// existence, assignee shape (TCK-0137: the actor rules).
fn validate_patch(conn: &Connection, patch: &TicketPatch) -> Result<(), TicketError> {
    if let Some(title) = &patch.title {
        validate_title(title)?;
    }
    if let Some(Some(theme)) = &patch.theme {
        validate_theme(conn, theme)?;
    }
    if let Some(Some(assignee)) = &patch.assignee {
        crate::actor::validate("assignee", assignee)?;
    }
    if let Some(reason) = &patch.reason {
        if patch.status.is_none() {
            return Err(reason_without_status());
        }
        crate::status_notes::reason(reason)?;
    }
    Ok(())
}

/// TCK-s19b: a reason is about a status.
pub fn reason_without_status() -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        "a reason needs a status — it is a note on a status change (the current status puts it \
         on the current one)",
    )
}

/// TCK-0137's stale-write Conflict: the stored revision is not the one
/// the writer read. Details `{expected_revision, current_revision}`.
pub fn stale_revision_error(id: &str, expected: &str, current: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Conflict,
        format!("{id} changed since revision {expected} (now {current}) — re-read it and retry"),
    )
    .with_details(serde_json::json!({
        "expected_revision": expected,
        "current_revision": current,
    }))
}

/// A claim of a ticket whose holder's lease ran out (TCK-6whs): taking it
/// over is a verb of its own, since its work may be half done.
fn expired_error(ticket: &Ticket, lease: &Lease) -> TicketError {
    let (id, holder) = (&ticket.id, ticket.assignee.as_deref().unwrap_or("nobody"));
    lost_lease_error(
        ticket,
        format!(
            "{id} is already claimed by {holder}, whose lease expired at {} — take it over: \
             `ticket task {id} reclaim`",
            lease.expires_at
        ),
    )
}

/// A reclaim of a ticket without an expired lease (TCK-6whs).
fn not_expired_error(ticket: &Ticket) -> TicketError {
    let id = &ticket.id;
    let message = match (&ticket.assignee, &ticket.lease) {
        (None, _) => format!("{id} is not claimed — claim it: `ticket task {id} claim`"),
        (Some(holder), None) => format!("{id} is claimed by {holder} without a lease"),
        (Some(holder), Some(lease)) => format!(
            "{id} is claimed by {holder}, whose lease runs until {}",
            lease.expires_at
        ),
    };
    lost_lease_error(ticket, message)
}

fn lost_lease_error(ticket: &Ticket, message: String) -> TicketError {
    TicketError::new(ErrorKind::Conflict, message).with_details(serde_json::json!({
        "assignee": ticket.assignee,
        "lease": ticket.lease,
        "claim": "lost",
    }))
}

/// TCK-0137's lost compare-and-set: the row's assignee is `current`, not
/// the `expected` the writer guarded on. Details `{assignee}`.
pub(super) fn claimed_error(
    id: &str,
    current: Option<&str>,
    expected: Option<&str>,
) -> TicketError {
    let message = match (current, expected) {
        (Some(holder), None) => format!("{id} is already claimed by {holder}"),
        (Some(holder), Some(expected)) => {
            format!("{id} is claimed by {holder}, not {expected}")
        }
        (None, Some(expected)) => format!("{id} is not claimed (expected {expected})"),
        (None, None) => format!("{id} changed concurrently — re-read it and retry"),
    };
    TicketError::new(ErrorKind::Conflict, message)
        .with_details(serde_json::json!({ "assignee": current, "claim": "lost" }))
}

/// Is `err` a lost claim — the guarded UPDATE's verdict, or a ticket that
/// closed or stopped being ready under the claimer (TCK-0137: `next --claim` moves on to the next
/// eligible ticket on exactly these)?
pub fn is_lost_claim(err: &TicketError) -> bool {
    err.details.get("claim").and_then(|value| value.as_str()) == Some("lost")
}

/// Titles are one non-empty line (SPEC §4.1). Whitespace-only is empty.
/// Control characters are rejected (TCK-0010 forward note, fixed at the
/// TCK-0017 import boundary): a `U+0001` in a title cannot round-trip
/// through the markdown mirror's YAML frontmatter — the renderer would
/// emit bytes no YAML reader parses — so the write path refuses it up
/// front (the mirror importer maps the rejection to a conflict and
/// preserves the file).
pub(crate) fn validate_title(title: &str) -> Result<(), TicketError> {
    if title.trim().is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "title cannot be empty (one line, non-blank)",
        ));
    }
    if title.contains('\n') || title.contains('\r') {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "title must be a single line (no newline characters)",
        ));
    }
    if let Some((index, ch)) = title.char_indices().find(|(_, ch)| ch.is_control()) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "title contains a control character (U+{:04X} at char {index}) — titles must \
                 round-trip through the markdown mirror's YAML frontmatter",
                u32::from(ch)
            ),
        ));
    }
    Ok(())
}

/// Themes must exist in the registry (the FK backs this; validated pre-write
/// for a precise error).
fn validate_theme(conn: &Connection, theme: &str) -> Result<(), TicketError> {
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM themes WHERE slug = ?1)",
            params![theme],
            |row| row.get(0),
        )
        .unwrap_or(false);
    if exists {
        return Ok(());
    }
    Err(TicketError::new(
        ErrorKind::Invalid,
        format!(
            "unknown theme {theme:?} — themes must exist before tickets reference them \
             (`ticket theme list` shows the registry)"
        ),
    )
    .with_details(serde_json::json!({ "theme": theme })))
}

/// "Cannot mutate a soft-deleted ticket" (restore first). Shared with the
/// comments module (TCK-0013).
pub(crate) fn deleted_mutation_error(id: &str, ticket: &Ticket) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "ticket {id} is deleted (at {}) — restore it before changing it \
             (`ticket task {id} restore`)",
            ticket.deleted_at.as_deref().unwrap_or_default()
        ),
    )
}

/// The shared invalid-status error (schema CHECK wording) — also used by the
/// CLI layer's `--status`/`move` parsing so the message has one source.
pub fn invalid_status(status: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "invalid status {status:?}: must be one of {}",
            TicketStatus::NAMES
        ),
    )
    .with_details(serde_json::json!({ "status": status, "valid": TicketStatus::NAMES }))
}

// --- filter SQL helpers ------------------------------------------------------

/// The shared WHERE-clause builder for [`Store::list_tickets`],
/// [`Store::list_tickets_with_counts`], and [`Store::count_tickets`]:
/// `(clauses, values)` with positional placeholders aligned to `values`
/// (all fields AND together; empty vecs mean "no filter").
fn filter_clauses(filter: &TicketFilter) -> (Vec<String>, Vec<SqlValue>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();
    if !filter.statuses.is_empty() {
        clauses.push(in_clause("status", &filter.statuses, &mut values));
    }
    if !filter.themes.is_empty() {
        clauses.push(in_clause("theme", &filter.themes, &mut values));
    }
    if let Some(release) = filter.release {
        values.push(SqlValue::from(release));
        clauses.push(format!("release = ?{}", values.len()));
    }
    if let Some(parent) = &filter.parent {
        values.push(SqlValue::Text(parent.clone()));
        clauses.push(format!(
            "id IN (SELECT child FROM parents WHERE parent = ?{})",
            values.len()
        ));
    }
    if filter.open_only {
        clauses.push("status IN ('idea','backlog','todo','doing')".to_string());
    }
    if filter.closed_only {
        clauses.push("status IN ('done','canceled')".to_string());
    }
    if filter.ready {
        values.push(SqlValue::Text(now_utc()));
        clauses.push(ready_clause(&format!("?{}", values.len())));
    }
    if let Some(ids) = &filter.ids {
        values.push(SqlValue::Text(serde_json::json!(ids).to_string()));
        clauses.push(format!(
            "id IN (SELECT value FROM json_each(?{}))",
            values.len()
        ));
    }
    match filter.deleted {
        DeletedFilter::Exclude => clauses.push("deleted_at IS NULL".to_string()),
        DeletedFilter::Only => clauses.push("deleted_at IS NOT NULL".to_string()),
        DeletedFilter::Include => {}
    }
    (clauses, values)
}

/// `<column> IN (?n, ?n+1, …)` with the values pushed onto `values` in
/// order (positional placeholders stay aligned with the parameter vec).
fn in_clause(column: &str, items: &[String], values: &mut Vec<SqlValue>) -> String {
    let placeholders = items
        .iter()
        .map(|item| {
            values.push(SqlValue::Text(item.clone()));
            format!("?{}", values.len())
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{column} IN ({placeholders})")
}

// --- board order (TCK-0080) ------------------------------------------------------

/// The id a [`BoardPosition`] names, if any.
fn position_target_id(position: &BoardPosition) -> Option<&str> {
    match position {
        BoardPosition::Top | BoardPosition::Bottom => None,
        BoardPosition::After(id) | BoardPosition::Before(id) => Some(id),
    }
}

/// One column's card order: `(id, card_rank)` for every non-deleted ticket
/// in `status`, rank-ordered (`(created_at, id)` breaking ties and ordering the
/// rank-free rows). The shared read for position math, re-spacing, and the
/// mirror's board file.
pub(crate) fn column_order(
    conn: &Connection,
    status: &str,
) -> Result<Vec<(String, Option<String>)>, TicketError> {
    let mut stmt = conn.prepare(
        "SELECT id, card_rank FROM tickets WHERE status = ?1 AND deleted_at IS NULL \
         ORDER BY card_rank, created_at, id",
    )?;
    let rows = stmt
        .query_map(params![status], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The append key for an open column: one step past its tail (TCK-0133:
/// creation and tail-seeded adoption — `num` no longer orders anything).
fn append_rank(conn: &Connection, status: &str) -> Result<String, TicketError> {
    // The fast path: one indexed probe of the column tail (the partial
    // `(status, card_rank)` index) — creation stays O(log n).
    let tail: Option<String> = conn
        .query_row(
            "SELECT card_rank FROM tickets WHERE status = ?1 AND deleted_at IS NULL \
             AND card_rank IS NOT NULL ORDER BY card_rank DESC LIMIT 1",
            params![status],
            |row| row.get(0),
        )
        .map(Some)
        .or_else(|err| match err {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            err => Err(err),
        })?;
    if let Ok(key) = rank::between(tail.as_deref(), None) {
        return Ok(key);
    }
    let mut rekeyed = Vec::new();
    // No `self_id` to skip: the row does not exist yet. A re-space here
    // (only on a malformed tail) is healed by the sync catch-up, which
    // rewrites any clean `ticket.md` whose `rank:` trails the database.
    rank_for_position(conn, status, &BoardPosition::Bottom, "", &mut rekeyed)
}

/// The rank that places `self_id` at `position` within the open column
/// `status`: a fractional key between the neighbors the position names
/// (exactly one row written). When the gap has run out, the cards around
/// the slot are re-spaced ([`rank::respace_window`] — TCK-0133: narrow,
/// since each re-keyed card rewrites its own `ticket.md`) and the
/// computation retried; a column holding an invalid key re-spaces whole.
/// Every re-keyed id other than `self_id` is pushed onto `rekeyed`. The
/// caller's transaction covers every write.
fn rank_for_position(
    conn: &Connection,
    status: &str,
    position: &BoardPosition,
    self_id: &str,
    rekeyed: &mut Vec<String>,
) -> Result<String, TicketError> {
    for attempt in 0..2 {
        let rows = column_order(conn, status)?;
        let neighbors: Vec<(&str, Option<&str>)> = rows
            .iter()
            .filter(|(id, _)| id != self_id)
            .map(|(id, rank)| (id.as_str(), rank.as_deref()))
            .collect();
        let invalid_target = |id: &str| {
            TicketError::new(
                ErrorKind::NotFound,
                format!(
                    "position target {id} is not a card of column {status:?} — `ticket list \
                     --status {status}` shows the column"
                ),
            )
        };
        // The insert slot among `neighbors` (`0` = head, `len` = tail).
        let slot = match position {
            BoardPosition::Top => 0,
            BoardPosition::Bottom => neighbors.len(),
            BoardPosition::After(target) => {
                neighbors
                    .iter()
                    .position(|(id, _)| id == target)
                    .ok_or_else(|| invalid_target(target))?
                    + 1
            }
            BoardPosition::Before(target) => neighbors
                .iter()
                .position(|(id, _)| id == target)
                .ok_or_else(|| invalid_target(target))?,
        };
        let prev = slot
            .checked_sub(1)
            .and_then(|index| neighbors.get(index))
            .and_then(|(_, rank)| *rank);
        let next = match position {
            // Appending looks only at the tail (the historical shape).
            BoardPosition::Bottom => None,
            _ => neighbors.get(slot).and_then(|(_, rank)| *rank),
        };
        match rank::between(prev, next) {
            Ok(key) => return Ok(key),
            Err(RankExhausted) if attempt == 0 => {
                let values: Option<Vec<i64>> = neighbors
                    .iter()
                    .map(|(_, rank)| rank::parse(*rank))
                    .collect();
                match values {
                    Some(values) => {
                        for (index, value) in rank::respace_window(&values, slot) {
                            let id = neighbors[index].0;
                            conn.execute(
                                "UPDATE tickets SET card_rank = ?1 WHERE id = ?2",
                                params![rank::key(value), id],
                            )?;
                            push_unique(rekeyed, id);
                        }
                    }
                    None => {
                        for id in respace_column(conn, status)? {
                            if id != self_id {
                                push_unique(rekeyed, &id);
                            }
                        }
                    }
                }
            }
            Err(RankExhausted) => {
                return Err(TicketError::new(
                    ErrorKind::Storage,
                    format!("column {status:?} ran out of rank keys even after a re-space"),
                ))
            }
        }
    }
    Err(TicketError::new(
        ErrorKind::Storage,
        format!("column {status:?} ran out of rank keys even after a re-space"),
    ))
}

fn push_unique(ids: &mut Vec<String>, id: &str) {
    if !ids.iter().any(|existing| existing == id) {
        ids.push(id.to_string());
    }
}

/// Renumber one column's ranks to fresh evenly spaced keys, preserving the
/// current order — the last-resort recovery of [`rank_for_position`] (a
/// column holding a NULL or malformed key). Returns the re-keyed ids (their
/// `ticket.md` `rank:` lines changed, TCK-0133). Bookkeeping: no
/// `modified_at` bump.
pub(crate) fn respace_column(conn: &Connection, status: &str) -> Result<Vec<String>, TicketError> {
    let rows = column_order(conn, status)?;
    let keys = rank::respace(rows.len());
    let mut changed = Vec::new();
    for ((id, old), key) in rows.iter().zip(keys) {
        if old.as_deref() == Some(key.as_str()) {
            continue;
        }
        conn.execute(
            "UPDATE tickets SET card_rank = ?1 WHERE id = ?2",
            params![key, id],
        )?;
        changed.push(id.clone());
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    //! TCK-r5p0: every branch of [`draw_ticket_id`] — scripted draws and
    //! planted rows on an in-memory, fully migrated database.
    use std::cell::Cell;

    use super::*;

    /// The 64 draw bits whose suffix starts with `prefix` (`a`s after it).
    fn bits(prefix: &str) -> u64 {
        prefix.bytes().rev().fold(0u64, |acc, ch| {
            let index = crate::ids::LETTERS
                .iter()
                .position(|&c| c == ch)
                .expect("a letter of an id") as u64;
            acc * 22 + index
        })
    }

    enum Vacant {
        Free,
        /// Conflict for these ids (an `<ID>-*` directory exists).
        Taken(&'static [&'static str]),
        /// An I/O failure probing this id.
        Fails(&'static str),
    }

    struct Case {
        name: &'static str,
        /// Scripted suffix prefixes; the last one repeats once exhausted.
        draws: Vec<&'static str>,
        rows: &'static [&'static str],
        /// (old_id, new_id)
        aliases: &'static [(&'static str, &'static str)],
        vacant: Vacant,
        expect: Result<&'static str, ErrorKind>,
        /// How many draws the allocation consumed.
        consumed: usize,
    }

    fn run(case: &Case) -> (Result<String, TicketError>, usize) {
        let mut conn = Connection::open_in_memory().unwrap();
        super::super::schema::migrate(&mut conn).unwrap();
        for id in case.rows {
            conn.execute(
                "INSERT INTO tickets (id, num, title, status, created_at, modified_at, \
                 desc_hash, spec_hash, revision) \
                 VALUES (?1, 1, 't', 'todo', 'x', 'x', '', '', '')",
                params![id],
            )
            .unwrap();
        }
        for (old, new) in case.aliases {
            conn.execute(
                "INSERT INTO ticket_aliases (old_id, new_id, migrated_at) VALUES (?1, ?2, 'x')",
                params![old, new],
            )
            .unwrap();
        }
        let next = Cell::new(0usize);
        let draw = || -> Result<u64, TicketError> {
            let index = next.get();
            next.set(index + 1);
            Ok(bits(case.draws[index.min(case.draws.len() - 1)]))
        };
        let vacant = |id: &str| -> Result<(), TicketError> {
            match &case.vacant {
                Vacant::Free => Ok(()),
                Vacant::Taken(ids) if ids.contains(&id) => {
                    Err(TicketError::new(ErrorKind::Conflict, "dir exists"))
                }
                Vacant::Fails(bad) if *bad == id => {
                    Err(TicketError::new(ErrorKind::Io, "disk on fire"))
                }
                _ => Ok(()),
            }
        };
        let result = draw_ticket_id(&conn, "TCK", &vacant, &draw);
        (result, next.get())
    }

    #[test]
    fn draw_ticket_id_matrix() {
        // `zzzz` is taken at every length the widening reaches.
        let taken = |n: usize| vec!["zzzz"; n];
        const TAKEN: &[&str] = &["TCK-zzzz", "TCK-zzzza", "TCK-zzzzaa", "TCK-zzzzaaa"];
        let then = |mut v: Vec<&'static str>, last: &'static str| {
            v.push(last);
            v
        };
        let cases = [
            Case {
                name: "first draw free",
                draws: vec!["kbvd"],
                rows: &[],
                aliases: &[],
                vacant: Vacant::Free,
                expect: Ok("TCK-kbvd"),
                consumed: 1,
            },
            Case {
                name: "existing row rejected",
                draws: vec!["kbvd", "mewa"],
                rows: &["TCK-kbvd"],
                aliases: &[],
                vacant: Vacant::Free,
                expect: Ok("TCK-mewa"),
                consumed: 2,
            },
            Case {
                name: "alias new_id rejected",
                draws: vec!["kbvd", "mewa"],
                rows: &[],
                aliases: &[("TCK-0001", "TCK-kbvd")],
                vacant: Vacant::Free,
                expect: Ok("TCK-mewa"),
                consumed: 2,
            },
            Case {
                name: "alias old_id rejected",
                draws: vec!["kbvd", "mewa"],
                rows: &[],
                aliases: &[("TCK-kbvd", "TCK-tttt")],
                vacant: Vacant::Free,
                expect: Ok("TCK-mewa"),
                consumed: 2,
            },
            Case {
                name: "vacant Conflict redraws",
                draws: vec!["kbvd", "mewa"],
                rows: &[],
                aliases: &[],
                vacant: Vacant::Taken(&["TCK-kbvd"]),
                expect: Ok("TCK-mewa"),
                consumed: 2,
            },
            Case {
                name: "vacant non-Conflict error propagates",
                draws: vec!["kbvd", "mewa"],
                rows: &[],
                aliases: &[],
                vacant: Vacant::Fails("TCK-kbvd"),
                expect: Err(ErrorKind::Io),
                consumed: 1,
            },
            Case {
                name: "7 rejects keep the base length",
                draws: then(taken(7), "kbvdx"),
                rows: TAKEN,
                aliases: &[],
                vacant: Vacant::Free,
                expect: Ok("TCK-kbvd"),
                consumed: 8,
            },
            Case {
                name: "8 rejects widen by one",
                draws: then(taken(ID_DRAW_WIDEN_EVERY), "kbvdxy"),
                rows: TAKEN,
                aliases: &[],
                vacant: Vacant::Free,
                expect: Ok("TCK-kbvdx"),
                consumed: 9,
            },
            Case {
                name: "16 rejects widen by two",
                draws: then(taken(2 * ID_DRAW_WIDEN_EVERY), "kbvdxyz"),
                rows: TAKEN,
                aliases: &[],
                vacant: Vacant::Free,
                expect: Ok("TCK-kbvdxy"),
                consumed: 17,
            },
            Case {
                name: "a free draw on the last attempt still wins",
                draws: then(taken(ID_DRAW_ATTEMPTS - 1), "kbvdxyzw"),
                rows: TAKEN,
                aliases: &[],
                vacant: Vacant::Free,
                expect: Ok("TCK-kbvdxyz"),
                consumed: ID_DRAW_ATTEMPTS,
            },
            Case {
                name: "gives up after ID_DRAW_ATTEMPTS draws",
                draws: taken(1),
                rows: TAKEN,
                aliases: &[],
                vacant: Vacant::Free,
                expect: Err(ErrorKind::Conflict),
                consumed: ID_DRAW_ATTEMPTS,
            },
        ];
        for case in &cases {
            let (result, consumed) = run(case);
            match (&result, case.expect) {
                (Ok(id), Ok(expected)) => assert_eq!(id, expected, "{}", case.name),
                (Err(err), Err(kind)) => {
                    assert_eq!(err.kind, kind, "{}: {}", case.name, err.message);
                    if kind == ErrorKind::Conflict {
                        assert!(
                            err.message.contains("could not allocate"),
                            "{}: {}",
                            case.name,
                            err.message
                        );
                    }
                }
                _ => panic!("{}: got {result:?}, want {:?}", case.name, case.expect),
            }
            assert_eq!(consumed, case.consumed, "{}: draws consumed", case.name);
        }
    }

    /// The base length follows the row count (tombstones included):
    /// 342 rows make the 343rd ticket draw five letters.
    #[test]
    fn draw_ticket_id_base_length_follows_the_row_count() {
        let mut conn = Connection::open_in_memory().unwrap();
        super::super::schema::migrate(&mut conn).unwrap();
        for n in 0..342 {
            if n == 341 {
                let id = draw_ticket_id(&conn, "TCK", &|_| Ok(()), &|| Ok(bits("kbvdx"))).unwrap();
                assert_eq!(id, "TCK-kbvd", "the 342nd");
            }
            conn.execute(
                "INSERT INTO tickets (id, num, title, status, created_at, modified_at, \
                 desc_hash, spec_hash, revision, deleted_at) \
                 VALUES (?1, ?2, 't', 'todo', 'x', 'x', '', '', '', 'x')",
                params![format!("OLD-{n:04}"), n],
            )
            .unwrap();
        }
        let id = draw_ticket_id(&conn, "TCK", &|_| Ok(()), &|| Ok(bits("kbvdx"))).unwrap();
        assert_eq!(id, "TCK-kbvdx");
    }
}
