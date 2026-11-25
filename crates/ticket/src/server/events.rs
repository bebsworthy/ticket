//! The SSE change feed (TCK-0021, SPEC §7 / Q-028): one per-project event
//! hub behind `GET /api/projects/{code}/events`, fed from two sources. The
//! cross-project feed, `GET /api/events`, is [`super::feed`] and shares
//! nothing with the hubs but frame plumbing.
//!
//! ## Shape (LOGGED)
//!
//! - **Per-project hubs, lazily created.** The server installs a global
//!   registry ([`HUBS`], a `OnceLock<Mutex<HashMap>>`) at boot; a project's
//!   [`EventHub`] — broadcast channel + replay ring + dedicated SQLite
//!   connection — is created the FIRST time that route selects the
//!   project, and then lives until the process exits. The journal sketch
//!   had the server installing hubs for projects at boot; creating them
//!   lazily keeps `counters` untouched (the `event` row only appears once
//!   someone actually listens) which preserves the TCK-0020 parity
//!   harness's byte-compare of twin databases, and costs nothing: an
//!   unwatched project has no subscribers to serve.
//! - **In-process writes** (the API handlers calling the `*_with` cores)
//!   emit through [`emit`] — a plain post-commit hook the cores call.
//!   CLI processes never install the registry, so the hook is one atomic
//!   load there: a no-op, zero cost. The hook NEVER blocks a write: the
//!   counter bump is a microsecond transaction on the hub's own
//!   connection, and `broadcast::Sender::send` never blocks (a full
//!   channel drops the oldest queued value for slow receivers — the
//!   designed backpressure, surfaced as `ev: gap`).
//! - **Cross-process writes** (a CLI subprocess while the server runs)
//!   are detected by a per-hub watcher task polling `PRAGMA
//!   data_version` on the hub's own connection every 250 ms. `data_version`
//!   does NOT change for a connection's own writes, which is exactly why
//!   the watcher needs its own connection: the shared `Arc<Mutex<Store>>`
//!   connection would never see its own (the server's) commits. A version
//!   bump reconciles: a full-world ticket diff (see
//!   [`HubInner::known_tickets`] for why this replaces the spec-sketch
//!   `modified_at > last_seen` query) plus, for the child tables,
//!   insert-only rowid sweeps (new rows announce exactly, and seed their
//!   tickets' fingerprint baselines in the same pass — so the first
//!   post-insert mutation diffs against the inserted rows, not against
//!   a baseline that lacks them) and per-ticket fingerprints over the
//!   rows at or below the watermark (edits/status flips/removals —
//!   child ops never bump the ticket revision, so the diff cannot see
//!   them) → synthetic events. Fingerprints are diffed PER DIMENSION:
//!   several mutations of one ticket inside one 250 ms window (answer
//!   then resolve, approve then resolve, an insert mutated before the
//!   announcing scan) each announce their OWN kind — the delta is never
//!   collapsed to a ranked single event (TCK-0027's Run 2 finding 1:
//!   the loop cadence legitimately lands two moves in one window, and
//!   the consumed loser never surfaces — no self-heal, since the feed
//!   stays "connected").
//! - **Unattributable commits** (TCK-0073): the ticket diff keys on the
//!   revision, a CONTENT hash — a cross-process round trip that
//!   completes inside one watcher window (a rename in the browser, a CLI
//!   rename back before the next tick) returns the row to its byte-level
//!   baselined revision and nets to ZERO nameable delta, even though
//!   `data_version` proved a commit. The watcher cannot reconstruct
//!   intermediate revisions (no history), so such a bump announces
//!   [`Change::unattributed_external_change`] — a `gap` frame with the
//!   event-stream-level gap shape — whose client remedy is refetch-everything.
//!   The same tail covers every other future "the diff cannot name it"
//!   commit (mirror-only writes, net-zero fingerprint aggregates) instead
//!   of leaving them to the paused-only fallback poll. It must not fire
//!   for a write of the similarity index, which is no change to the
//!   project ([`IndexPrint`], TCK-1qaa), and never
//!   for the TAIL of a write an earlier tick already attributed: a
//!   mirror-regenerating mutation is a run of commits (the domain row,
//!   then each regenerated file's `mirror_*` bookkeeping) under the
//!   writer's cross-process mirror lock, so the watcher reconciles only
//!   BETWEEN mirror batches (TCK-fgq3): it try-acquires that lock around
//!   the `data_version` read and the scan, leaves a bump pending while
//!   the lock is busy, and reconciles anyway after
//!   [`WATCH_MAX_DEFER`] busy ticks (~2 s) so a long batch never
//!   freezes the feed.
//! - **Dedupe:** the server's own writes bump the watcher's data_version
//!   too, so reconciliation cross-checks each candidate against the
//!   replay ring before synthesizing — an in-process event suppresses
//!   the synthetic twin. A mirror-batch writer emits before it releases
//!   the lock, so its twins are always in the ring by the time the
//!   watcher can scan; [`EventHub::announce`]'s 25 ms grace stays the
//!   safety net for the commit↦emit race of writers outside the lock
//!   (DB-only stream and claim writes).
//! - **Comments on documents** (TCK-qg4r) are in no table, so nothing of the
//!   above sees them: each tick also looks at their log's file
//!   ([`DocLogWatch`]). It is the one source of `doc_comment`, for the
//!   server's own writes too.
//! - **Event ids** are monotonic `counters` rows (`event`, INSERT OR
//!   IGNORE at first use — no schema migration; ids persist across
//!   restarts so `Last-Event-ID` resume stays meaningful). The SSE writer
//!   also keeps a 1000-entry in-memory ring for replay.
//!
//! ## Wire contract
//!
//! `text/event-stream` + `Cache-Control: no-cache`; named events
//! (`event: task|comment|question|theme|link|asset|stream|changes|doc_comment|sync|hello|gap`) each carry
//! an `id:` (the monotonic seq) and a JSON `data:` payload of identity,
//! never content — clients refetch the resource via normal GETs, which
//! makes gap-recovery trivial:
//!
//! ```jsonc
//! {"type":"task","id":"TCK-0042","rev":"e0f5aa42","kind":"created"}
//! {"type":"comment","id":"c-000123","ticket":"TCK-0042","kind":"created"}
//! {"type":"question","id":"q-000045","ticket":"TCK-0042","kind":"answered"}
//! {"type":"theme","id":"feature","kind":"created"}
//! {"type":"link","kind":"changed","ticket":"TCK-0042"}
//! {"type":"asset","id":"a-7k2m9xq","ticket":"TCK-0042","kind":"replaced","rev":"<sha256>"}
//! {"type":"stream","kind":"changed"}          // TCK-0138, id-less
//! {"type":"changes","kind":"seen"}            // TCK-sscm, id-less
//! {"type":"doc_comment","kind":"changed"}     // TCK-qg4r, id-less
//! {"type":"sync","summary":{"conflicts":1,"missing":0,"extra":0}}
//! ```
//!
//! On connect the server sends `event: hello` with the project's current
//! `max(tickets.modified_at)` snapshot tag plus the SPA fallback contract
//! (`fallback.poll_ms`; see [`HELLO_FALLBACK_MS`]). `Last-Event-ID`
//! reconnects get the ring replay (older-than-ring gaps are honest
//! `event: gap`s) and a forced reconciliation sweep. A heartbeat comment
//! (default 15 s, `$TICKET_SSE_HEARTBEAT_MS` test hook) keeps proxies
//! alive; idle watchers emit nothing. Shutdown ends every event stream cleanly
//! (the [`AppState`](super::AppState) watch channel) so the drain never
//! waits on a live SSE connection.
//!
//! ## Known blind spots (documented)
//!
//! External (CLI-subprocess) `link`/`theme` writes were the GATE-3 MEDIUM
//! blind spot — they touch no ticket row and insert no comment/question
//! row, so the reconcile could not see them and a CONNECTED view (theme
//! manager) stayed stale until reload (the fallback poll only runs while
//! paused). TCK-0031 closed it: the reconcile now also diffs a
//! registry-wide theme fingerprint and per-ticket link fingerprints
//! ([`HubInner::theme_print`], [`HubInner::link_prints`]) — external
//! theme/link writes synthesize id-less `theme`/`link` events exactly
//! like the child-table synthetics, deduped against the in-process
//! twins by the same ring floors. Their residues: the theme aggregate
//! cannot name the slug and the link aggregate cannot name the other
//! endpoint (clients refetch `/api/themes` / the ticket family); a
//! change that nets to an identical aggregate inside one 250 ms window
//! (add+remove of the same edge, a hash-collision-zero theme edit) no
//! longer stays silent — since TCK-0073 the delta-less bump announces
//! the unattributed `gap` (see [`Change::unattributed_external_change`])
//! — and an EDIT of a comment inserted and edited inside ONE window
//! remains invisible as a distinct event (the insert text is unknowable
//! from the aggregate; the created event's refetch still converges the
//! view), while a question's full lifecycle in-window announces every
//! stage. External restores and purges ARE detected (the ticket diff
//! sees the row's tombstone flip and the row's disappearance), and
//! external comment/question mutations ARE detected (the per-ticket
//! child fingerprints — see [`HubInner::comment_prints`]).

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use tokio::sync::broadcast;

use crate::consts::{TICKET_DB_FILE, TICKET_DIR_NAME};
use crate::doc_comments::Places;
use crate::error::{ErrorKind, TicketError};
use crate::model::Ticket;
use crate::project::resolution::ResolvedProject;
use crate::store::FileId;

use super::AppState;

/// Broadcast channel capacity (spec: 256; a slow consumer lags and gets
/// `ev: gap` instead of unbounded buffering).
pub(super) const BROADCAST_CAPACITY: usize = 256;

/// Replay ring length for `Last-Event-ID` resume (spec: last 1000).
const RING_CAPACITY: usize = 1000;

/// Cross-process poll cadence (spec: 250 ms — well under the ~1 s
/// acceptance bar for a CLI move to move a card).
const WATCH_TICK: Duration = Duration::from_millis(250);

/// How many consecutive watcher ticks may defer a pending `data_version`
/// bump because another writer holds the mirror lock (TCK-fgq3): 8 ticks
/// (~2 s). Past it the tick reconciles anyway — a long `ticket sync` or a
/// write loop must not freeze the feed, and the worst a mid-batch scan
/// costs is one spurious refetch-everything `gap`.
const WATCH_MAX_DEFER: u32 = 8;

/// The reconcile's commit↦emit grace (see [`EventHub::announce`]): a
/// `*_with` core commits, then emits a breath later; a synthetic twin
/// announced inside that breath is a duplicate. 25 ms is three orders
/// past the actual window and noise against the 250 ms cadence.
const EMIT_GRACE: Duration = Duration::from_millis(25);

/// The `reason` line on the watcher's unattributed-change gap frame
/// (TCK-0073): a `data_version` bump whose reconcile found no nameable
/// delta — canonically a cross-process round trip (a rename and back)
/// landing back on the baselined revision inside one watcher window.
const UNATTRIBUTED_GAP_REASON: &str =
    "external commit with no attributable ticket, child, theme, or link delta";

/// The `reason` line on the board-order gap frame (TCK-0080): the
/// whole-board order fingerprint moved — canonically a rank-only drag (a
/// same-column reorder or an imported `rank:` line, TCK-0133), which never
/// moves a ticket revision. The client remedy is the event-stream gap one:
/// refetch everything visible (the board re-sorts).
const BOARD_ORDER_GAP_REASON: &str = "external commit moved the board order";

/// Default heartbeat cadence (spec: 15 s). `$TICKET_SSE_HEARTBEAT_MS`
/// overrides it — the integration-test hook (the house
/// `$TICKET_SERVE_SLOW_MS` pattern: child-process env, parallel-safe).
const HEARTBEAT: Duration = Duration::from_secs(15);

/// The SPA fallback contract carried in `hello` (TCK-0023 wiring): when
/// `EventSource` fails, poll-refetch the active view on this cadence.
/// All views already render from fetch-on-mount, so the fallback is about
/// freshness, not correctness.
pub(super) const HELLO_FALLBACK_MS: u64 = 10_000;

/// The `counters.name` for event sequence numbers (runtime-inserted —
/// `INSERT OR IGNORE` at first use, no migration; the journal's call).
const EVENT_COUNTER: &str = "event";

// --- the change model --------------------------------------------------------

/// Which resource a change event names (spec event types).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChangeType {
    Task,
    Comment,
    Question,
    Theme,
    Link,
    /// TCK-0087: asset mutations (add/remove/restore/caption/rename, a
    /// replace with the new sha256 as its `rev`, and the external-CLI
    /// synthetics from the asset fingerprint). The id-less aggregate
    /// cannot name WHICH asset moved on the synthetic path; clients
    /// refetch the ticket family.
    Asset,
    /// TCK-0138: the work streams moved (set, clear, a stream claim
    /// or release). Id-less: the client refetches `/streams`.
    Stream,
    /// TCK-sscm: a reader of the change list marked it as seen. Id-less:
    /// the client refetches `/api/changes`.
    Changes,
    /// TCK-qg4r: the log of the comments on documents moved. Id-less: the
    /// client refetches what it shows of them.
    DocComment,
    Sync,
    /// The watcher observed a commit it could not attribute to any
    /// ticket/child/theme/link delta (TCK-0073: a cross-process round
    /// trip landing back on the baselined revision inside one watcher
    /// window nets to zero revision delta — e.g. a rename followed by a
    /// CLI rename back within ~250 ms). Rendered like the
    /// event-stream-level `gap` frames: the client refetches everything.
    Gap,
}

impl ChangeType {
    /// The SSE `event:` name and JSON `type` value.
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeType::Task => "task",
            ChangeType::Comment => "comment",
            ChangeType::Question => "question",
            ChangeType::Theme => "theme",
            ChangeType::Link => "link",
            ChangeType::Asset => "asset",
            ChangeType::Stream => "stream",
            ChangeType::Changes => "changes",
            ChangeType::DocComment => "doc_comment",
            ChangeType::Sync => "sync",
            ChangeType::Gap => "gap",
        }
    }
}

/// One change's identity — what the `*_with` cores hand to [`emit`]
/// post-commit. Payloads carry identity, not content (spec).
#[derive(Debug, Clone)]
pub(crate) struct Change {
    pub ty: ChangeType,
    /// `created|updated|deleted|restored|…` — the spec leaves the
    /// vocabulary per type open.
    pub kind: &'static str,
    /// The changed resource's id (ticket/comment/question id, theme slug;
    /// empty for `sync`).
    pub id: String,
    /// Owning ticket for comment/question/link events.
    pub ticket: Option<String>,
    /// The ticket revision at commit time (the watcher's dedupe key).
    pub rev: Option<String>,
    /// The `sync` summary block.
    pub summary: Option<Value>,
}

impl Change {
    /// A ticket event from the committed row (kinds: `created`, `updated`,
    /// `deleted`, `restored`).
    pub fn task(kind: &'static str, ticket: &Ticket) -> Self {
        Change {
            ty: ChangeType::Task,
            kind,
            id: ticket.id.clone(),
            ticket: None,
            rev: Some(ticket.revision.clone()),
            summary: None,
        }
    }

    /// A purge: the row is gone, so there is no revision to carry.
    pub fn task_purged(id: &str) -> Self {
        Change {
            ty: ChangeType::Task,
            kind: "deleted",
            id: id.to_string(),
            ticket: None,
            rev: None,
            summary: None,
        }
    }

    /// A link change naming one affected endpoint (the stored edge's two
    /// endpoints each get one — `blocked_by` is derived on read, so both
    /// views changed).
    pub fn link(ticket: &str) -> Self {
        Change {
            ty: ChangeType::Link,
            kind: "changed",
            id: String::new(),
            ticket: Some(ticket.to_string()),
            rev: None,
            summary: None,
        }
    }

    /// An asset event (`created|updated|deleted|restored`) naming its
    /// ticket — the in-process twins carry the asset id. `updated` is a
    /// caption or a name; moved bytes are [`Change::asset_replaced`].
    pub fn asset(kind: &'static str, id: &str, ticket: &str) -> Self {
        Change {
            ty: ChangeType::Asset,
            kind,
            id: id.to_string(),
            ticket: Some(ticket.to_string()),
            rev: None,
            summary: None,
        }
    }

    /// The asset's bytes moved (TCK-33rh, kind `replaced`): `rev` is the
    /// new sha256.
    pub fn asset_replaced(asset: &crate::model::Asset) -> Self {
        Change {
            rev: Some(asset.sha256.clone()),
            ..Change::asset("replaced", &asset.id, &asset.ticket)
        }
    }

    /// A comment event (`created|updated|closed|reopened|deleted`).
    pub fn comment(kind: &'static str, id: &str, ticket: &str) -> Self {
        Change {
            ty: ChangeType::Comment,
            kind,
            id: id.to_string(),
            ticket: Some(ticket.to_string()),
            rev: None,
            summary: None,
        }
    }

    /// A question event (`created|answered|approved|resolved|reopened|
    /// edited`, TCK-6cbv `clarified|unclarified|unapproved|unanswered`).
    pub fn question(kind: &'static str, id: &str, ticket: &str) -> Self {
        Change {
            ty: ChangeType::Question,
            kind,
            id: id.to_string(),
            ticket: Some(ticket.to_string()),
            rev: None,
            summary: None,
        }
    }

    /// A theme event (`created|updated|deleted`) — themes are registry
    /// rows; the slug is the id.
    pub fn theme(kind: &'static str, slug: &str) -> Self {
        Change {
            ty: ChangeType::Theme,
            kind,
            id: slug.to_string(),
            ticket: None,
            rev: None,
            summary: None,
        }
    }

    /// A work-stream event (TCK-0138): `{"type":"stream","kind":"changed"}` — the
    /// in-process cores and the watcher's streams fingerprint emit the same
    /// shape, so the ring dedupe matches them.
    pub fn stream() -> Self {
        Change {
            ty: ChangeType::Stream,
            kind: "changed",
            id: String::new(),
            ticket: None,
            rev: None,
            summary: None,
        }
    }

    /// A change mark moved (TCK-sscm): `{"type":"changes","kind":"seen"}`.
    pub fn changes() -> Self {
        Change {
            ty: ChangeType::Changes,
            kind: "seen",
            id: String::new(),
            ticket: None,
            rev: None,
            summary: None,
        }
    }

    /// The log of the comments on documents moved (TCK-qg4r).
    fn doc_comment() -> Self {
        Change {
            ty: ChangeType::DocComment,
            kind: "changed",
            id: String::new(),
            ticket: None,
            rev: None,
            summary: None,
        }
    }

    /// The post-run sync summary (spec: `{"type":"sync","summary":…}`).
    pub fn sync(conflicts: usize, missing: usize, extra: usize) -> Self {
        Change {
            ty: ChangeType::Sync,
            kind: "ran",
            id: String::new(),
            ticket: None,
            rev: None,
            summary: Some(json!({
                "conflicts": conflicts,
                "missing": missing,
                "extra": extra,
            })),
        }
    }

    /// A synthetic event the watcher derives from a changed row (the
    /// revision rides along for ring dedupe).
    fn task_synthetic(id: String, rev: String, kind: &'static str) -> Self {
        Change {
            ty: ChangeType::Task,
            kind,
            id,
            ticket: None,
            rev: Some(rev),
            summary: None,
        }
    }

    /// The watcher's "a commit landed that I cannot attribute" event
    /// (TCK-0073): the `data_version` bump proved a cross-process write,
    /// but the full diff found nothing nameable — the canonical case is
    /// a round trip (a rename, a CLI rename back) completing inside one
    /// watcher window, which returns the row to its byte-identical
    /// baselined revision. The payload rides the
    /// event-stream-level gap shape (`{"type":"gap","reason":…}`) — the
    /// client's remedy is the same: refetch everything visible.
    fn unattributed_external_change() -> Self {
        Change {
            ty: ChangeType::Gap,
            kind: UNATTRIBUTED_GAP_REASON,
            id: String::new(),
            ticket: None,
            rev: None,
            summary: None,
        }
    }

    /// A per-ticket synthetic the child-fingerprint sweep derives: the
    /// aggregates cannot name the changed row, so the event names the
    /// ticket and the client refetches its comment list.
    fn comment_synthetic(kind: &'static str, ticket: &str) -> Self {
        Change {
            ty: ChangeType::Comment,
            kind,
            id: String::new(),
            ticket: Some(ticket.to_string()),
            rev: None,
            summary: None,
        }
    }

    /// [`Change::comment_synthetic`] for questions.
    fn question_synthetic(kind: &'static str, ticket: &str) -> Self {
        Change {
            ty: ChangeType::Question,
            kind,
            id: String::new(),
            ticket: Some(ticket.to_string()),
            rev: None,
            summary: None,
        }
    }

    /// The `data:` JSON — present fields only, alphabetical (serde_json's
    /// BTree-backed map; the house envelope is alphabetical for the same
    /// reason).
    fn payload(&self) -> String {
        let mut map = Map::new();
        map.insert("type".into(), json!(self.ty.as_str()));
        if self.ty == ChangeType::Gap {
            // The gap wire shape matches the event-stream-level gap frames
            // (`{"type":"gap","reason":…}` — see `gap_frame`): no
            // kind/id/rev fields, one honest cause line.
            map.insert("reason".into(), json!(self.kind));
            return Value::Object(map).to_string();
        }
        map.insert("kind".into(), json!(self.kind));
        if !self.id.is_empty() {
            map.insert("id".into(), json!(self.id));
        }
        if let Some(ticket) = &self.ticket {
            map.insert("ticket".into(), json!(ticket));
        }
        if let Some(rev) = &self.rev {
            map.insert("rev".into(), json!(rev));
        }
        if let Some(summary) = &self.summary {
            map.insert("summary".into(), summary.clone());
        }
        Value::Object(map).to_string()
    }
}

/// One change with its monotonic sequence number — the ring entry and the
/// broadcast payload (cloned per receiver).
#[derive(Debug, Clone)]
pub(crate) struct SequencedChange {
    pub seq: u64,
    pub change: Change,
}

// --- the global registry + emit hook ------------------------------------------

/// The per-project hubs, keyed by canonical project root. `None` (the
/// CLI) means every [`emit`] is one atomic load and returns.
static HUBS: OnceLock<Mutex<HashMap<PathBuf, Arc<EventHub>>>> = OnceLock::new();

/// Install the registry at server boot (idempotent; CLI never calls it).
pub(crate) fn install_registry() {
    let _ = HUBS.set(Mutex::new(HashMap::new()));
}

/// The post-commit emit hook the `*_with` cores call. A no-op unless the
/// server installed the registry AND someone opened its feed for the
/// project — and even then it never blocks or fails the caller's write:
/// counter-allocation failures are logged and dropped.
pub(crate) fn emit(resolved: &ResolvedProject, change: Change) {
    let Some(registry) = HUBS.get() else {
        return;
    };
    let hub = {
        let map = registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.get(&resolved.root).cloned()
    };
    if let Some(hub) = hub {
        hub.emit(change);
    }
}

/// The hub for `root`, creating it (and its watcher task) on first use.
/// Requires [`install_registry`] (the server's boot) — the CLI never
/// reaches this, and a server that somehow skipped the boot step gets a
/// house 500, never a panic.
fn ensure_hub(
    root: &Path,
    project: Option<MirrorWatch>,
    doc_log: Option<DocLogWatch>,
) -> Result<Arc<EventHub>, TicketError> {
    let empty = Mutex::new(HashMap::new());
    let registry = HUBS.get().unwrap_or(&empty);
    let mut map = registry
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(hub) = map.get(root) {
        return Ok(Arc::clone(hub));
    }
    let mut hub = EventHub::new(root)?;
    hub.mirror = project;
    hub.doc_log = doc_log;
    let hub = Arc::new(hub);
    map.insert(root.to_path_buf(), Arc::clone(&hub));
    spawn_watcher(Arc::clone(&hub));
    Ok(hub)
}

// --- the hub -------------------------------------------------------------------

/// The newest event seq ever allocated (the persistent `counters` row; 0
/// before the first allocation). Read-only: the row is created only by
/// allocation.
fn allocated_seq(conn: &Connection) -> u64 {
    conn.query_row(
        "SELECT value FROM counters WHERE name = ?1",
        params![EVENT_COUNTER],
        |row| row.get::<_, i64>(0),
    )
    .map(|value| value.max(0) as u64)
    .unwrap_or(0)
}

/// One project's change feed: a dedicated SQLite connection (event-id
/// allocation, `data_version` polling, reconcile reads), the replay ring,
/// and the broadcast fan-out. All mutation of [`HubInner`] happens under
/// its mutex — including the seq→ring→broadcast sequence, which is what
/// makes id order, ring order, and delivery order the same order.
pub(crate) struct EventHub {
    sender: broadcast::Sender<SequencedChange>,
    inner: Mutex<HubInner>,
    /// TCK-0134: the project's mirror probe — `None` in unit tests that
    /// build a bare hub.
    mirror: Option<MirrorWatch>,
    /// TCK-qg4r: the log of the comments on documents, likewise.
    doc_log: Option<DocLogWatch>,
    /// The project root — whose cross-process mirror lock the watcher
    /// try-acquires around every scan (see [`EventHub::poll_external_changes`]).
    root: PathBuf,
    /// The newest allocated seq when this hub took its boot snapshot
    /// (TCK-wjqn). A nonzero `Last-Event-ID` at or below it was handed
    /// out before this hub watched anything — by a previous process, or
    /// before a hub reset — so writes between that event and the boot
    /// snapshot (a CLI move while the server was down) are in neither the
    /// ring nor the reconcile baseline: the resume must answer an honest
    /// `gap`.
    boot_seq: u64,
}

#[cfg(test)]
thread_local! {
    // TCK-se8t: a test hook run once between a watcher tick's pre-flight
    // and its `last` update — where a change lands "mid-tick".
    static AFTER_WATCH_TICK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// The watcher's view of the mirror on disk (TCK-0134): a pull or a
/// checkout changes files without touching the database, so
/// `data_version` alone never sees it. Each tick compares the repository
/// fingerprint and the task dir mtime (a handful of syscalls) with the
/// last values; on a change it runs the mutation pre-flight under the
/// project mutex and the mirror lock — both TRY-acquired, so a busy
/// project simply retries next tick. Imports bump `data_version` and the
/// ordinary reconcile announces them; a paused or conflicted outcome is
/// announced as the existing `sync` change.
pub(crate) struct MirrorWatch {
    project: Arc<Mutex<ResolvedProject>>,
    /// The last probe (fingerprint, task-dir mtime) acted upon.
    last: Mutex<crate::mirror::checkout::Probe>,
}

impl MirrorWatch {
    /// Watch `project`, starting from its current probe (a hub's birth is
    /// the feed's world: nothing is announced for older moves — the next
    /// mutation's pre-flight handles them).
    pub(crate) fn new(
        project: Arc<Mutex<ResolvedProject>>,
        start: crate::mirror::checkout::Probe,
    ) -> Self {
        MirrorWatch {
            project,
            last: Mutex::new(start),
        }
    }
}

/// The watcher's view of the log of the comments on documents (TCK-qg4r):
/// the file says by itself whether it moved, so a look takes no lock and
/// reads nothing.
pub(crate) struct DocLogWatch {
    path: PathBuf,
    last: Mutex<DocLogPrint>,
}

/// The file's identity and its time and size; `None` without a file. A
/// write replaces the file, so the identity moves even within one tick of
/// the clock.
type DocLogPrint = Option<(Option<FileId>, String)>;

impl DocLogWatch {
    /// Watch the file at `path`, starting from what is there now.
    fn new(path: &Path) -> Self {
        DocLogWatch {
            path: path.to_path_buf(),
            last: Mutex::new(doc_log_print(path)),
        }
    }

    /// Did the file move since the last look?
    fn moved(&self) -> bool {
        let now = doc_log_print(&self.path);
        let mut last = self
            .last
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::replace(&mut *last, now.clone()) != now
    }
}

fn doc_log_print(path: &Path) -> DocLogPrint {
    let meta = std::fs::metadata(path).ok()?;
    Some((FileId::from_metadata(&meta), crate::docs::stamp(&meta)))
}

struct HubInner {
    conn: Connection,
    ring: VecDeque<SequencedChange>,
    /// The last-reconciled ticket world: id → (revision, tombstoned).
    ///
    /// The spec sketches reconciliation as `WHERE modified_at >
    /// last_seen`, but that comparison provably drops writes:
    /// `modified_at` has SECOND resolution (same-second writes) and
    /// `monotonic_after` deliberately pushes a rapidly-written ticket's
    /// timestamp into the FUTURE relative to the wall clock — a later
    /// external write stamped with the real `now` lands below the
    /// watermark forever. Diffing the full `(id → revision, tombstone)`
    /// map instead is exact, covers external restores and purges (the
    /// timestamp sweep cannot see either), and costs one narrow scan of
    /// a personal-scale table per `data_version` bump — the cheap gate
    /// that already bounds every reconcile. (LOGGED deviation from the
    /// spec sketch; the shape — external change ⇒ synthetic event — is
    /// unchanged.)
    known_tickets: HashMap<String, SeenTicket>,
    /// Last covered `comments`/`questions` rowid (insert-only tables, so
    /// rowid is a clean high-water mark).
    watermark_comment_rowid: i64,
    watermark_question_rowid: i64,
    /// Per-ticket fingerprints of the comment rows at or below the
    /// watermark — cheap SQL aggregates that move on every child
    /// mutation the ticket diff cannot see (edits, status flips,
    /// removals: TCK-0013/0015 keep the ticket revision unchanged for
    /// child ops). Rows ABOVE the watermark are excluded from the DIFF
    /// on purpose: the insert sweep announces them exactly, and
    /// excluding them keeps a pure insert from dirtying the fingerprint
    /// (API parity — no second, row-less event after the in-process
    /// `created` twin). The rows the sweep announces are SEED-ed into
    /// this map in the same pass (see [`seed_comment_prints`]), so the
    /// baseline always describes the announced world — the first
    /// post-insert mutation diffs against the inserted rows instead of
    /// being swallowed as the "new" baseline.
    comment_prints: HashMap<String, CommentPrint>,
    /// [`HubInner::comment_prints`] for questions (answers, approvals,
    /// resolutions — status/flag flips on existing rows).
    question_prints: HashMap<String, QuestionPrint>,
    /// The registry-wide theme fingerprint and the per-ticket link
    /// fingerprints (TCK-0031): external CLI theme/link writes touch no
    /// ticket row and no comment/question row, so these two aggregates
    /// are what lets the reconcile see them at all — the GATE-3 MEDIUM
    /// staleness finding (a connected theme manager stayed stale forever
    /// because no swept table moved and the fallback poll only runs
    /// while paused). Same shape as the child prints above: diffed on
    /// every `data_version` bump, synthetic id-less events, deduped
    /// against the ring's in-process twins.
    theme_print: ThemePrint,
    link_prints: HashMap<String, LinkPrint>,
    /// Per-ticket asset fingerprints (TCK-0087) — same role as the two
    /// aggregates above, for the assets table.
    asset_prints: HashMap<String, AssetPrint>,
    /// The whole-board order fingerprint (TCK-0080): a rank-only drag
    /// (same-column reorder, board-file import) moves no ticket revision,
    /// so the ticket diff cannot see it — this aggregate is what lets the
    /// reconcile announce a board-order gap to connected boards.
    board_print: BoardPrint,
    /// The work streams' fingerprint (TCK-0138): a hash over their three
    /// tables in order — their writes touch no ticket row, so this is what lets
    /// the reconcile announce an external `stream set`/`claim` as `stream`.
    streams_print: u64,
    /// The change marks' fingerprint (TCK-sscm): a mark moves nothing else,
    /// and must not read as an unattributed commit.
    marks_print: i64,
    /// The similarity index's fingerprint (TCK-1qaa): writing it moves
    /// nothing a client shows.
    index_print: IndexPrint,
    /// The ring-seq vintage of the reconcile maps above: a ring twin at
    /// or below it belongs to a delta an earlier scan already consumed,
    /// so fingerprint synthetics only dedupe against YOUNGER twins (see
    /// [`ring_covers_change`]).
    reconciled_seq: u64,
    /// The ring-seq floor for matching an id-less candidate against a
    /// PRIOR SCAN'S OWN id-less synthetics — bumped to the ring's back
    /// AFTER a reconcile finishes emitting. [`HubInner::reconciled_seq`]
    /// alone cannot serve both dedupe classes: it is snapshotted in
    /// phase 1, BEFORE the same scan's phase-2 emissions, so those
    /// emissions sit ABOVE the next scan's `reconciled_seq` — matching
    /// them on it would swallow the NEXT same-kind delta of the same
    /// ticket (resolve q-1 announced, resolve q-2 one window later:
    /// gone). In-process twins carry row ids and keep the phase-1 floor;
    /// id-less ring entries answer to this post-emission floor.
    synthetic_seq: u64,
    /// Last seen `PRAGMA data_version` — unchanged means nobody else
    /// wrote since the last tick.
    data_version: i32,
    /// Consecutive ticks that saw a `data_version` bump but found the
    /// mirror lock busy (capped at [`WATCH_MAX_DEFER`]).
    deferred_ticks: u32,
}

impl EventHub {
    /// Open the hub's own connection and snapshot the watermarks (the
    /// "boot snapshot": changes after this point are the feed's world).
    fn new(root: &Path) -> Result<EventHub, TicketError> {
        let db_path = root.join(TICKET_DIR_NAME).join(TICKET_DB_FILE);
        let conn = Connection::open(&db_path).map_err(|err| {
            TicketError::new(
                ErrorKind::Storage,
                format!(
                    "cannot open the event connection {}: {err}",
                    db_path.display()
                ),
            )
        })?;
        // WAL persists in the database file; the busy timeout matters for
        // the counter writes (the shared connection may hold a write txn).
        conn.busy_timeout(Duration::from_millis(5000))?;
        let known_tickets = scan_tickets(&conn);
        let watermark_comment_rowid = conn
            .query_row("SELECT COALESCE(MAX(rowid), 0) FROM comments", (), |row| {
                row.get(0)
            })
            .unwrap_or(0);
        let watermark_question_rowid = conn
            .query_row("SELECT COALESCE(MAX(rowid), 0) FROM questions", (), |row| {
                row.get(0)
            })
            .unwrap_or(0);
        let comment_prints = scan_comment_prints(&conn, 0, watermark_comment_rowid);
        let mut question_prints = scan_question_prints(&conn, 0, watermark_question_rowid);
        merge_approved_counts(&conn, &mut question_prints, 0, watermark_question_rowid);
        let theme_print = scan_theme_print(&conn);
        let link_prints = scan_link_prints(&conn);
        let asset_prints = scan_asset_prints(&conn);
        let board_print = scan_board_print(&conn);
        let streams_print = scan_streams_print(&conn);
        let marks_print = scan_marks_print(&conn);
        let index_print = scan_index_print(&conn);
        let data_version = conn
            .query_row("PRAGMA data_version", (), |row| row.get(0))
            .unwrap_or(0);
        let boot_seq = allocated_seq(&conn);
        let (sender, _) = broadcast::channel(BROADCAST_CAPACITY);
        Ok(EventHub {
            mirror: None,
            doc_log: None,
            root: root.to_path_buf(),
            boot_seq,
            sender,
            inner: Mutex::new(HubInner {
                conn,
                ring: VecDeque::new(),
                known_tickets,
                watermark_comment_rowid,
                watermark_question_rowid,
                comment_prints,
                question_prints,
                theme_print,
                link_prints,
                asset_prints,
                board_print,
                streams_print,
                marks_print,
                index_print,
                reconciled_seq: 0,
                synthetic_seq: 0,
                data_version,
                deferred_ticks: 0,
            }),
        })
    }

    /// A new live subscriber.
    fn subscribe(&self) -> broadcast::Receiver<SequencedChange> {
        self.sender.subscribe()
    }

    /// The hello snapshot tag: the project's current `max(modified_at)`
    /// (`None` for an empty project — a fresh SPA refetches everything).
    fn snapshot_tag(&self) -> Option<String> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner
            .conn
            .query_row("SELECT MAX(modified_at) FROM tickets", (), |row| {
                row.get::<_, Option<String>>(0)
            })
            .unwrap_or(None)
    }

    /// The newest ring seq (0 when nothing has been emitted yet) — the
    /// `id:` hello carries and the fresh-client dedupe floor.
    fn latest_seq(&self) -> u64 {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.ring.back().map(|event| event.seq).unwrap_or(0)
    }

    /// Ring entries with `seq > after`, oldest first (the `Last-Event-ID`
    /// replay).
    fn ring_after(&self, after: u64) -> Vec<SequencedChange> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner
            .ring
            .iter()
            .filter(|event| event.seq > after)
            .cloned()
            .collect()
    }

    /// The oldest retained seq (0 for an empty ring) — whether the replay
    /// can actually cover the client's `Last-Event-ID`.
    fn ring_oldest(&self) -> u64 {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.ring.front().map(|event| event.seq).unwrap_or(0)
    }

    /// The newest seq ever allocated (the `counters` row; 0 before the
    /// first allocation) — persistent across restarts, unlike the
    /// in-memory ring, so a reconnect can tell a future
    /// `Last-Event-ID` (ahead of it) from a continuity break (behind it
    /// with an empty ring). Read-only: the row is created only by
    /// allocation.
    fn newest_seq(&self) -> u64 {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        allocated_seq(&inner.conn)
    }

    /// The in-process emit: seq → ring → broadcast, under one lock hold.
    /// Infallible by contract (allocation errors are logged and dropped —
    /// a lost event is recoverable by refetch, a failed write is not).
    fn emit(&self, change: Change) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.emit_locked(&mut inner, change);
    }

    fn emit_locked(&self, inner: &mut HubInner, change: Change) {
        let seq = match allocate_seq(&mut inner.conn) {
            Ok(seq) => seq,
            Err(err) => {
                tracing::warn!("cannot allocate an event id, dropping event: {err}");
                return;
            }
        };
        let event = SequencedChange { seq, change };
        inner.ring.push_back(event.clone());
        while inner.ring.len() > RING_CAPACITY {
            inner.ring.pop_front();
        }
        // Never blocks: a full channel drops the oldest queued value for
        // slow receivers (they get RecvError::Lagged → `ev: gap`), and no
        // receivers is not an error worth acting on.
        let _ = self.sender.send(event);
    }

    /// The watcher tick: cheap `data_version` compare; reconcile only
    /// when another process (or the server's own shared connection —
    /// also "another" connection from here) committed, and only BETWEEN
    /// mirror batches (TCK-fgq3).
    ///
    /// A mirror-regenerating mutation is not one commit: the domain write,
    /// its in-process emits, then each regenerated file's `mirror_*`
    /// bookkeeping autocommits — all under the writer's mirror lock. A
    /// tick landing inside that run attributed the domain row, and the
    /// next tick saw the bookkeeping tail bump `data_version` with no
    /// nameable delta: a spurious unattributed `gap`. So a bump is only
    /// consumed while the lock is free (try-acquired, held across the
    /// `data_version` read and the scan): a busy lock leaves the bump
    /// pending and the next free tick sees the whole batch as one delta —
    /// with its in-process twins already in the ring. Capped at
    /// [`WATCH_MAX_DEFER`] consecutive busy ticks.
    fn poll_external_changes(&self) {
        if self.doc_log.as_ref().is_some_and(DocLogWatch::moved) {
            self.emit(Change::doc_comment());
        }
        // TCK-0134: the mirror probe first — its imports commit before the
        // data_version read below, so this same tick announces them.
        let mirror_ran = self.watch_mirror();
        // The cheap gate first, lock-free: an idle tick never touches the
        // lock file.
        {
            let inner = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match read_data_version(&inner.conn) {
                Some(version) if version != inner.data_version => {}
                _ => return,
            }
        }
        let guard = match self.try_mirror_lock() {
            Some(guard) => Some(guard),
            None => {
                let mut inner = self
                    .inner
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                inner.deferred_ticks += 1;
                if inner.deferred_ticks < WATCH_MAX_DEFER {
                    // Mid-batch: leave the bump pending for a free tick.
                    return;
                }
                // Starved: reconcile anyway (today's behaviour).
                None
            }
        };
        let (candidates, index_only) = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            inner.deferred_ticks = 0;
            // Re-read under the lock: the batch that held it is complete.
            let Some(version) = read_data_version(&inner.conn) else {
                return;
            };
            if version == inner.data_version {
                return;
            }
            inner.data_version = version;
            let indexed = inner.index_print;
            let candidates = self.scan_locked(&mut inner);
            (candidates, inner.index_print.only_indexed(indexed))
        };
        drop(guard);
        // A bump the diff cannot attribute is still a real commit the
        // clients must see (TCK-0073): announce the refetch-everything
        // gap instead of silently absorbing the write. The forced
        // reconnect sweep (`reconcile_now`) deliberately does NOT do
        // this — finding nothing missed is the normal reconnect case.
        // The probe's own bookkeeping commit (the recorded fingerprint or
        // task-dir mtime) is not an external change worth a refetch, and
        // neither is a write of the similarity index.
        if !self.announce(candidates) && !mirror_ran && !index_only {
            self.emit(Change::unattributed_external_change());
        }
    }

    /// Try-acquire the project's mirror lock (zero wait). `None` means
    /// another writer — an API core on a request thread or another
    /// process — is mid-batch. The unsupported-filesystem fallback
    /// (an unlocked guard) counts as acquired: there is no batch boundary
    /// to wait for.
    fn try_mirror_lock(&self) -> Option<crate::mirror::lock::MirrorLock> {
        crate::mirror::lock::with_wait_limit(Duration::ZERO, || {
            crate::mirror::lock::acquire_root(&self.root)
        })
        .ok()
    }

    /// The mirror probe (see [`MirrorWatch`]): `true` when the pre-flight
    /// ran this tick.
    fn watch_mirror(&self) -> bool {
        let Some(watch) = &self.mirror else {
            return false;
        };
        let resolved = match watch.project.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return false,
        };
        let now = crate::mirror::checkout::probe(&resolved);
        {
            let last = watch
                .last
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *last == now {
                return false;
            }
        }
        let outcome = crate::mirror::lock::with_wait_limit(Duration::ZERO, || {
            crate::mirror::checkout::watch_tick(&resolved)
                .and_then(|tick| Ok((tick, crate::mirror::checkout::active_pause(&resolved)?)))
        });
        let ((report, acted), pause) = match outcome {
            Ok(outcome) => outcome,
            Err(err) => {
                // A busy mirror lock (or a failed pass): retry next tick.
                tracing::debug!("mirror probe deferred: {err}");
                return false;
            }
        };
        #[cfg(test)]
        if let Some(hook) = AFTER_WATCH_TICK.with(|slot| slot.borrow_mut().take()) {
            hook();
        }
        // TCK-se8t: record the probe the pre-flight ACTED on, never a
        // fresh one — a ref move or a directory landing during the tick
        // then differs from `last`, and the next tick runs the
        // (idempotent) pre-flight again. With none (an unadopted backlog)
        // the probe read before the tick serves: equally conservative.
        *watch
            .last
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = acted.unwrap_or(now);
        drop(resolved);
        if pause.is_some() || !report.conflicts.is_empty() {
            let (drifted, new_dirs) = pause
                .as_ref()
                .map_or((0, 0), |pause| (pause.drifted, pause.new_dirs));
            self.emit(Change::sync(
                report.conflicts.len().max(drifted),
                0,
                new_dirs,
            ));
        }
        true
    }

    /// A forced reconcile (the `Last-Event-ID` reconnect sweep). Like
    /// the tick it scans only between mirror batches: a busy lock skips
    /// the sweep — the pending bump is the next free tick's.
    fn reconcile_now(&self) {
        let Some(guard) = self.try_mirror_lock() else {
            return;
        };
        let candidates = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            self.scan_locked(&mut inner)
        };
        drop(guard);
        self.announce(candidates);
    }

    /// Phase 2 of the two-phase sweep. Phase 1 ([`EventHub::scan_locked`],
    /// under the hub lock and the mirror lock) hands back the candidate
    /// synthetic events; this phase — with the mirror lock already
    /// released — waits out
    /// [`EMIT_GRACE`] and re-checks each candidate against the ring
    /// before emitting. The grace closes the commit↦emit race: a
    /// `*_with` core commits its store write (bumping `data_version`)
    /// a moment BEFORE its emit call lands the in-process twin in the
    /// ring, and a reconcile landing inside that window must not
    /// announce the twin twice. Returns whether the scan found any
    /// nameable delta at all — `false` means the observed write(s)
    /// carried nothing the diff can see (all candidates empty), which
    /// the caller may surface as an unattributed gap. The grace stays the
    /// safety net for writers outside the mirror lock (DB-only stream and
    /// claim writes); mirror-batch writers have emitted before the
    /// watcher can take the lock.
    fn announce(&self, candidates: Vec<Candidate>) -> bool {
        if candidates.is_empty() {
            return false;
        }
        std::thread::sleep(EMIT_GRACE);
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for candidate in candidates {
            if !ring_covers_change(
                &inner.ring,
                &candidate.change,
                candidate.since,
                inner.synthetic_seq,
            ) {
                self.emit_locked(&mut inner, candidate.change);
            }
        }
        // This scan's own id-less synthetics are now the floor for the
        // NEXT scan's id-less matches (see [`HubInner::synthetic_seq`]):
        // a prior scan's emission must never swallow the next same-kind
        // delta of the same ticket.
        inner.synthetic_seq = inner
            .ring
            .back()
            .map(|event| event.seq)
            .unwrap_or(inner.synthetic_seq);
        true
    }

    /// Phase 1: diff the ticket world ([`HubInner::known_tickets`] —
    /// see its docs for why this is not the spec-sketch
    /// `modified_at > last_seen` query) plus the child sweeps — rowid
    /// inserts announce exactly, per-ticket fingerprints catch mutations
    /// of pre-existing rows — update the maps, and return the candidate
    /// synthetic events (the caller dedupes them against the ring after
    /// the grace).
    fn scan_locked(&self, inner: &mut HubInner) -> Vec<Candidate> {
        let mut candidates: Vec<Candidate> = Vec::new();
        // The reconcile maps' ring-seq vintage: fingerprint candidates
        // dedupe against twins YOUNGER than this (see
        // [`HubInner::reconciled_seq`]).
        let floor = inner.reconciled_seq;
        // 1. Tickets: full-world diff.
        let scanned = scan_tickets(&inner.conn);
        let gone: Vec<String> = inner
            .known_tickets
            .keys()
            .filter(|id| !scanned.contains_key(*id))
            .cloned()
            .collect();
        for (id, now) in &scanned {
            let mut since = 0;
            let kind = match inner.known_tickets.get(id) {
                // New row since the last pass.
                None => "created",
                Some(seen) => {
                    match (seen.tombstoned, now.tombstoned) {
                        (false, true) => "deleted",
                        (true, false) => "restored",
                        // TCK-6whs: a heartbeat keeps the revision, so an
                        // older event of this very revision is not its twin.
                        (_, _) if seen.revision == now.revision && seen.hold != now.hold => {
                            since = floor.max(inner.synthetic_seq);
                            "updated"
                        }
                        // Same revision, same tombstone: comment/question
                        // ops bump only `modified_at` — the child sweep
                        // (in-process) or rowid/fingerprint sweep
                        // (external) owns the announcement; a task event
                        // here would be noise.
                        (_, _) if seen.revision == now.revision => continue,
                        _ => "updated",
                    }
                }
            };
            candidates.push(Candidate {
                change: Change::task_synthetic(id.clone(), now.revision.clone(), kind),
                since,
            });
        }
        for id in gone {
            // The row is gone entirely: an external purge (an in-process
            // purge emits its own `task_purged` event, which the ring
            // dedupe matches — both carry no revision).
            candidates.push(Candidate {
                change: Change::task_purged(&id),
                since: 0,
            });
        }
        inner.known_tickets = scanned;

        // 2. Comments. New rows announce exactly via the rowid sweep; the
        //    fingerprint over PRE-EXISTING rows catches the mutations the
        //    ticket diff cannot see (edit/close/reopen/remove never bump
        //    the revision). The sweep and the fingerprint baseline are
        //    one step: the rows the sweep announces are folded into the
        //    STORED baseline in the same pass (seeded at their as-swept
        //    state), so the next diff runs against the announced world.
        //    Without the seeding the baseline lags one sweep behind the
        //    watermark, and the first scan after an insert batch is the
        //    lagging one: a ticket booted from empty reaches it with no
        //    baseline entry, so its first post-insert mutation is
        //    swallowed as the "new" baseline (TCK-0025's Run 2 finding),
        //    while a ticket with older rows echoes the inserts themselves
        //    as a phantom `updated`. The high-water mark is read FIRST
        //    and bounds both the sweep and the seed, keeping the pass
        //    airtight: rows committed after the read stay beyond the
        //    watermark for the next sweep; rows committed before it are
        //    swept and seeded together.
        let mut prints = scan_comment_prints(&inner.conn, 0, inner.watermark_comment_rowid);
        for (ticket, print) in &prints {
            if let Some(old) = inner.comment_prints.get(ticket) {
                for kind in print.delta_kinds(old) {
                    candidates.push(Candidate {
                        change: Change::comment_synthetic(kind, ticket),
                        since: floor,
                    });
                }
            }
        }
        let next = max_rowid(&inner.conn, "comments").unwrap_or(inner.watermark_comment_rowid);
        if next > inner.watermark_comment_rowid {
            for (id, ticket) in
                sweep_ids(&inner.conn, "comments", inner.watermark_comment_rowid, next)
            {
                candidates.push(Candidate {
                    change: Change::comment("created", &id, &ticket),
                    since: 0,
                });
            }
            // Seed flips (TCK-0027's Run 2 finding 1): a swept row mutated
            // AFTER its insert but BEFORE this scan must announce BOTH the
            // exact-id `created` AND the flip — seeding at the as-swept
            // state alone would absorb the flip into the baseline. A
            // comment inserts open and live, so every nonzero
            // mutation dimension in the seed IS a post-insert op; a pure
            // insert seeds zero and announces only its `created`.
            for (ticket, kinds) in seed_comment_prints(
                &mut prints,
                &inner.conn,
                inner.watermark_comment_rowid,
                next,
            ) {
                for kind in kinds {
                    candidates.push(Candidate {
                        change: Change::comment_synthetic(kind, &ticket),
                        since: floor,
                    });
                }
            }
            inner.watermark_comment_rowid = next;
        }
        inner.comment_prints = prints;

        // 3. Questions — same shape (answer/approve/resolve are status
        //    and flag flips on existing rows; `question approve` also
        //    flips a `suggestions.approved` flag, folded in separately).
        //    The diff is PER DIMENSION: an approval, a resolution, and an
        //    answer movement each announce their own kind, so two
        //    mutations inside one 250 ms window surface as two events
        //    (the ranked-single-kind diff consumed the loser forever).
        let mut prints = scan_question_prints(&inner.conn, 0, inner.watermark_question_rowid);
        merge_approved_counts(&inner.conn, &mut prints, 0, inner.watermark_question_rowid);
        for (ticket, print) in &prints {
            if let Some(old) = inner.question_prints.get(ticket) {
                for kind in print.delta_kinds(old) {
                    candidates.push(Candidate {
                        change: Change::question_synthetic(kind, ticket),
                        since: floor,
                    });
                }
            }
        }
        let next = max_rowid(&inner.conn, "questions").unwrap_or(inner.watermark_question_rowid);
        if next > inner.watermark_question_rowid {
            for (id, ticket) in sweep_ids(
                &inner.conn,
                "questions",
                inner.watermark_question_rowid,
                next,
            ) {
                candidates.push(Candidate {
                    change: Change::question("created", &id, &ticket),
                    since: 0,
                });
            }
            // Seed flips, the question twin: every question inserts open,
            // answerless, and unapproved, so the seed's mutation
            // dimensions diff exactly against the inserted state — an
            // inserted row that was answered AND resolved before this
            // scan announces `created` + `answered` + `resolved`, none
            // consumed. Pure inserts stay one `created` each (API parity),
            // and in-process twins still suppress the seed's synthetics
            // (the `since` floor dedupes them against the ring).
            for (ticket, kinds) in seed_question_prints(
                &mut prints,
                &inner.conn,
                inner.watermark_question_rowid,
                next,
            ) {
                for kind in kinds {
                    candidates.push(Candidate {
                        change: Change::question_synthetic(kind, &ticket),
                        since: floor,
                    });
                }
            }
            inner.watermark_question_rowid = next;
        }
        inner.question_prints = prints;

        // 4. Themes (TCK-0031): registry-wide fingerprint diff — external
        //    `theme add/rename/delete` writes touch nothing the sweeps
        //    above can see. The synthetic is id-less (the aggregate cannot
        //    name the slug); the client refetches /api/themes. The
        //    in-process API twins carry the slug and suppress the
        //    synthetic through the same `since` floor as the children.
        let themes = scan_theme_print(&inner.conn);
        if let Some(kind) = themes.delta_kind(&inner.theme_print) {
            candidates.push(Candidate {
                change: Change {
                    ty: ChangeType::Theme,
                    kind,
                    id: String::new(),
                    ticket: None,
                    rev: None,
                    summary: None,
                },
                since: floor,
            });
        }
        inner.theme_print = themes;

        // 5. Links (TCK-0031): per-ticket fingerprints over both edge
        //    tables — each endpoint of a moved edge gets its own
        //    `changed` synthetic, exactly the two-event shape the
        //    in-process link ops emit (`Change::link`), so the client's
        //    existing invalidation (ticket family + badge + board) applies
        //    unchanged.
        let links = scan_link_prints(&inner.conn);
        let mut moved: Vec<String> = inner
            .link_prints
            .keys()
            .chain(links.keys())
            .filter(|ticket| {
                let old = inner.link_prints.get(*ticket).copied().unwrap_or_default();
                let new = links.get(*ticket).copied().unwrap_or_default();
                new.changed(&old)
            })
            .cloned()
            .collect();
        moved.sort();
        moved.dedup();
        for ticket in &moved {
            candidates.push(Candidate {
                change: Change::link(ticket),
                since: floor,
            });
        }
        inner.link_prints = links;

        // 5b. Assets (TCK-0087): per-ticket fingerprints — each moved
        //     ticket gets one id-less `changed` synthetic, the same shape
        //     the in-process asset ops emit, so the client's invalidation
        //     (ticket family, assets panel) applies unchanged.
        let assets = scan_asset_prints(&inner.conn);
        let mut moved_assets: Vec<String> = inner
            .asset_prints
            .keys()
            .chain(assets.keys())
            .filter(|ticket| {
                let old = inner.asset_prints.get(*ticket).copied().unwrap_or_default();
                let new = assets.get(*ticket).copied().unwrap_or_default();
                new.changed(&old)
            })
            .cloned()
            .collect();
        moved_assets.sort();
        moved_assets.dedup();
        for ticket in &moved_assets {
            candidates.push(Candidate {
                change: Change::asset("changed", "", ticket),
                since: floor,
            });
        }
        inner.asset_prints = assets;

        // 5c. The work streams (TCK-0138): one fingerprint over them all; a
        //     move announces the id-less `stream` event the in-process cores
        //     emit (deduped against them by the same floors).
        let streams = scan_streams_print(&inner.conn);
        if streams != inner.streams_print {
            candidates.push(Candidate {
                change: Change::stream(),
                since: floor,
            });
        }
        inner.streams_print = streams;

        // 5d. The change marks (TCK-sscm).
        let marks = scan_marks_print(&inner.conn);
        if marks != inner.marks_print {
            candidates.push(Candidate {
                change: Change::changes(),
                since: floor,
            });
        }
        inner.marks_print = marks;

        // 5e. The similarity index (TCK-1qaa): announced as nothing.
        inner.index_print = scan_index_print(&inner.conn);

        // 6. Board order (TCK-0080): the order-sensitive whole-board
        //    fingerprint — a rank-only drag (same-column reorder, or an
        //    imported ticket.md `rank:` line, TCK-0133) moves no ticket
        //    revision, so the
        //    diff above cannot see it. Announced as the event-stream-level gap
        //    frame with a dedicated reason (id-less by nature — the
        //    aggregate names an ordering, not a row), and ONLY when the
        //    scan found nothing else: a move whose revision changed (or
        //    any other nameable delta) already makes clients refetch the
        //    lists, and the board order rides along — a second, redundant
        //    gap would be noise. In-process drags behave the same: their
        //    revision is untouched, so the gap is their announcement.
        let board = scan_board_print(&inner.conn);
        let board_moved = board.mass != inner.board_print.mass;
        if board_moved && candidates.is_empty() {
            candidates.push(Candidate {
                change: Change {
                    ty: ChangeType::Gap,
                    kind: BOARD_ORDER_GAP_REASON,
                    id: String::new(),
                    ticket: None,
                    rev: None,
                    summary: None,
                },
                since: floor,
            });
        }
        inner.board_print = board;

        // The maps now describe this scan's world (the lock was held
        // throughout, so the ring could not move under the read).
        inner.reconciled_seq = inner
            .ring
            .back()
            .map(|event| event.seq)
            .unwrap_or(inner.reconciled_seq);
        candidates
    }
}

/// Rows of an insert-only child table in `after < rowid <= before`, in
/// rowid order: `(id, ticket)`. The upper bound is the high-water mark
/// read BEFORE the sweep runs, so a row committed after that read stays
/// beyond the watermark for the next pass — nothing slips under the
/// advancing mark unswept.
fn sweep_ids(conn: &Connection, table: &str, after: i64, before: i64) -> Vec<(String, String)> {
    let sql =
        format!("SELECT id, ticket FROM {table} WHERE rowid > ?1 AND rowid <= ?2 ORDER BY rowid");
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([after, before], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

/// The table's current rowid high-water mark (`None` only on a query
/// error — the caller treats that as "nothing new to sweep" and keeps
/// the old watermark, so the next pass retries).
fn max_rowid(conn: &Connection, table: &str) -> Option<i64> {
    let sql = format!("SELECT COALESCE(MAX(rowid), 0) FROM {table}");
    conn.query_row(&sql, (), |row| row.get::<_, i64>(0)).ok()
}

/// What the reconcile diff compares of a ticket. `hold` is the claim's stamp
/// and lease (TCK-6whs): a heartbeat moves nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SeenTicket {
    revision: String,
    tombstoned: bool,
    hold: String,
}

/// The full ticket world for the reconcile diff. A few narrow columns — no documents — so even a scan of
/// the whole table is cheap at this tool's scale, and it only runs when
/// `data_version` says something changed.
fn scan_tickets(conn: &Connection) -> HashMap<String, SeenTicket> {
    let mut world = HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, revision, CASE WHEN deleted_at IS NULL THEN 0 ELSE 1 END, \
         COALESCE(claimed_at, '') || ' ' || COALESCE(lease_expires_at, '') FROM tickets",
    ) else {
        return world;
    };
    let Ok(rows) = stmt.query_map((), |row| {
        Ok((
            row.get::<_, String>(0)?,
            SeenTicket {
                revision: row.get(1)?,
                tombstoned: row.get::<_, i64>(2)? != 0,
                hold: row.get(3)?,
            },
        ))
    }) else {
        return world;
    };
    for (id, state) in rows.flatten() {
        world.insert(id, state);
    }
    world
}

/// One phase-1 synthetic candidate: the change plus the ring-seq
/// vintage of the world it was diffed against. Task and row-id twins
/// ignore the vintage (their match is exact; a heartbeat's is not, so it
/// carries one); per-ticket fingerprint
/// synthetics dedupe only against twins YOUNGER than `since` — a twin
/// at or below it belongs to a delta an earlier scan already consumed.
struct Candidate {
    change: Change,
    since: u64,
}

/// The per-ticket fingerprint of the comment rows that existed at the
/// last sweep: cheap SQL aggregates (see [`scan_comment_prints`]) that
/// move on every child mutation the ticket diff cannot see (child ops
/// never bump the ticket revision). Coarsely counted by design — the
/// synthetic names the ticket, not the row.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct CommentPrint {
    count: i64,
    max_rowid: i64,
    text_len: i64,
    closed: i64,
    removed: i64,
}

impl CommentPrint {
    /// The synthetic kinds for the `old → self` delta, ONE PER DETECTED
    /// OP (empty when nothing moved) — removals, close/reopen flips, and
    /// text edits announce independently, so two ops inside one window
    /// both surface (TCK-0027's Run 2 finding 1: the ranked single kind
    /// consumed the loser). The close aggregate is a signed count, so a
    /// close and a reopen of DIFFERENT rows that net to zero stay
    /// invisible — the aggregate's known residue.
    fn delta_kinds(&self, old: &Self) -> Vec<&'static str> {
        let mut kinds = Vec::new();
        if self.removed > old.removed {
            kinds.push("deleted");
        }
        if self.closed > old.closed {
            kinds.push("closed");
        } else if self.closed < old.closed {
            kinds.push("reopened");
        }
        // A text edit: the mass moved with no removal in the window (a
        // removal also moves the mass, so an edit beside it cannot be
        // separated — the deletion wins and the edit rides the client's
        // refetch).
        if self.text_len != old.text_len && self.removed == old.removed {
            kinds.push("updated");
        }
        kinds
    }

    /// The post-insert flip kinds folded into a sweep seed: a comment
    /// inserts OPEN and live, so every nonzero closed/removed count in
    /// the seed IS a post-insert op. (An edit of a just-inserted comment
    /// cannot be told from its insert text — the aggregate's residue;
    /// the question twin has no such blind spot.)
    fn seed_kinds(&self) -> Vec<&'static str> {
        let mut kinds = Vec::new();
        if self.removed > 0 {
            kinds.push("deleted");
        }
        if self.closed > 0 {
            kinds.push("closed");
        }
        kinds
    }

    /// Fold a DISJOINT row range's aggregate into this print (the
    /// baseline seeding): counted fields add, the rowid high-water mark
    /// maxes.
    fn absorb(&mut self, other: Self) {
        self.count += other.count;
        self.max_rowid = self.max_rowid.max(other.max_rowid);
        self.text_len += other.text_len;
        self.closed += other.closed;
        self.removed += other.removed;
    }
}

/// [`CommentPrint`] for questions: status counts, the approved-
/// suggestion count, the answer-text mass, and (TCK-0106) the reopen
/// mass — the sum of `revised_at` epoch seconds, which every reopen moves
/// (each stamp is strictly later than the last) — and (TCK-sydn) the edit
/// mass, the sum of `edited_at` epoch seconds, likewise. TCK-6cbv adds
/// the approved-position mass (the sum of approved option numbers — a
/// single-choice switch keeps the count and moves it), the answer count
/// (an unanswer drops it), and the clarify count and mass (the sum of
/// `clarify_at` epoch seconds — a replaced request moves it).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct QuestionPrint {
    count: i64,
    max_rowid: i64,
    answered: i64,
    resolved: i64,
    approved: i64,
    answer_len: i64,
    revised: i64,
    edited: i64,
    approved_mass: i64,
    answers: i64,
    flagged: i64,
    clarify: i64,
}

impl QuestionPrint {
    /// The synthetic kinds for the `old → self` delta, ONE PER DETECTED
    /// OP (empty when nothing moved): an approval, a resolution, and an
    /// answer movement announce independently — two mutations of one
    /// ticket inside one 250 ms window surface as two events (the old
    /// ranked single kind consumed the loser forever; TCK-0027's Run 2
    /// finding 1). The answer arithmetic: each approval answers an OPEN
    /// question (+1 `answered`) at most, each resolution un-answers one
    /// (-1), so an answered count rising beyond
    /// `approvals - resolutions` — or any answer-text mass change — is
    /// an answer op the other kinds cannot explain. A reopen (TCK-0106,
    /// the reopen mass moved) announces `reopened`; its resolved →
    /// answered flips are the reopen's, not answer ops, so the net
    /// resolved drop is credited back before the answer arithmetic. An
    /// edit (TCK-sydn, the edit mass moved) announces `edited`; the
    /// approvals and answered count it may clear only fall, which no
    /// other kind reads as an op. TCK-6cbv: a single-choice switch keeps
    /// the approved count and moves the position mass (`approved`); a
    /// fall in approvals no edit or reopen explains is `unapproved`; a
    /// fall in answers is `unanswered` (its text-mass change is not an
    /// answer); a new or replaced clarify request is `clarified`, and a
    /// flag that fell with no decision or edit beside it `unclarified`.
    /// Ranked approved, unapproved, resolved, reopened, answered,
    /// unanswered, edited, clarified, unclarified for a stable
    /// announcement order.
    fn delta_kinds(&self, old: &Self) -> Vec<&'static str> {
        let mut kinds = Vec::new();
        let approvals = self.approved.saturating_sub(old.approved);
        let resolutions = self.resolved.saturating_sub(old.resolved);
        let reopened = self.revised != old.revised;
        let edited = self.edited != old.edited;
        if approvals > 0
            || (self.approved == old.approved && self.approved_mass != old.approved_mass)
        {
            kinds.push("approved");
        }
        if self.approved < old.approved && !edited && !reopened {
            kinds.push("unapproved");
        }
        if resolutions > 0 {
            kinds.push("resolved");
        }
        if reopened {
            kinds.push("reopened");
        }
        let mut answers = self.answered - old.answered - approvals + resolutions;
        if reopened {
            answers -= old.resolved.saturating_sub(self.resolved);
        }
        let unanswered = self.answers < old.answers;
        if answers > 0 || (self.answer_len != old.answer_len && !unanswered) {
            kinds.push("answered");
        }
        if unanswered {
            kinds.push("unanswered");
        }
        if edited {
            kinds.push("edited");
        }
        if self.flagged > old.flagged
            || (self.flagged == old.flagged && self.clarify != old.clarify)
        {
            kinds.push("clarified");
        }
        let decided = kinds
            .iter()
            .any(|kind| matches!(*kind, "approved" | "answered" | "edited"));
        if self.flagged < old.flagged && !decided {
            kinds.push("unclarified");
        }
        kinds
    }

    /// The post-insert flip kinds folded into a sweep seed: every
    /// question inserts OPEN, answerless, and unapproved — the zero
    /// print IS the inserted state — so the seed's mutation dimensions
    /// diff exactly against it. A row answered AND resolved before the
    /// announcing scan announces both flips beside its `created`; a pure
    /// insert seeds zero everywhere and announces nothing here (API
    /// parity).
    fn seed_kinds(&self) -> Vec<&'static str> {
        self.delta_kinds(&Self::default())
    }

    /// [`CommentPrint::absorb`] for questions (the approved count adds
    /// too — the seeding range is disjoint from the diff range).
    fn absorb(&mut self, other: Self) {
        self.count += other.count;
        self.max_rowid = self.max_rowid.max(other.max_rowid);
        self.answered += other.answered;
        self.resolved += other.resolved;
        self.approved += other.approved;
        self.answer_len += other.answer_len;
        self.revised += other.revised;
        self.edited += other.edited;
        self.approved_mass += other.approved_mass;
        self.answers += other.answers;
        self.flagged += other.flagged;
        self.clarify += other.clarify;
    }
}

/// The per-ticket asset fingerprint (TCK-0087): asset ops touch no ticket
/// row the diff can see (the revision deliberately excludes siblings), so
/// this aggregate is what lets the reconcile announce external CLI asset
/// writes at all. Count plus an order-independent mass (FNV-1a over
/// id·filename·sha256·caption·version·tombstone) — every op moves it, a
/// replace and back inside one window too (the version only grows); the
/// synthetic is id-less and the client refetches the ticket family, exactly
/// the link aggregate's residue.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct AssetPrint {
    count: i64,
    mass: u64,
}

impl AssetPrint {
    fn changed(&self, old: &Self) -> bool {
        self != old
    }
}

/// Scan the per-ticket asset fingerprints (one table walk; assets are
/// low-frequency — no watermark sweep machinery, the link_prints shape).
fn scan_asset_prints(conn: &Connection) -> HashMap<String, AssetPrint> {
    let mut prints: HashMap<String, AssetPrint> = HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT ticket, id, filename, sha256, COALESCE(caption, ''), \
         CAST(version AS TEXT), COALESCE(deleted_at, '') FROM assets",
    ) else {
        return prints;
    };
    let Ok(rows) = stmt.query_map((), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
        ))
    }) else {
        return prints;
    };
    for row in rows.flatten() {
        let (ticket, id, filename, sha256, caption, version, deleted) = row;
        let mut mass: u64 = 0xcbf2_9ce4_8422_2325;
        for field in [&id, &filename, &sha256, &caption, &version, &deleted] {
            for byte in field.as_bytes() {
                mass ^= u64::from(*byte);
                mass = mass.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        let print = prints.entry(ticket).or_default();
        print.count += 1;
        print.mass = print.mass.wrapping_add(mass);
    }
    prints
}

/// The registry-wide theme fingerprint (TCK-0031, closing the GATE-3
/// MEDIUM staleness finding): themes are not ticket-scoped and have no
/// child rows, so this is ONE aggregate over the whole table — the row
/// count plus an order-independent mass (the wrapping sum of a per-row
/// FNV-1a hash over `slug · name · description · color`). Every theme
/// mutation moves it: create/delete move the count, and a
/// rename/description/color edit moves the mass (the hash, unlike a
/// length sum, catches same-length renames). Residue (documented): the
/// aggregate cannot name the slug, so the synthetic is id-less and the
/// client refetches `/api/themes`; and a theoretical hash-collision net
/// of zero within one 250 ms window stays invisible — the fallback poll
/// and the next real change cover it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct ThemePrint {
    count: i64,
    mass: i64,
}

impl ThemePrint {
    /// The synthetic kind for the `old → self` delta: count up = a theme
    /// was created, count down = deleted, anything else that moved = an
    /// edit (rename/description/color — the mass decides).
    fn delta_kind(&self, old: &Self) -> Option<&'static str> {
        if self.count > old.count {
            Some("created")
        } else if self.count < old.count {
            Some("deleted")
        } else if self.mass != old.mass {
            Some("updated")
        } else {
            None
        }
    }
}

/// FNV-1a 64 over the row's identity fields (one theme row's contribution
/// to the [`ThemePrint`] mass). Not a hash contract — just a cheap
/// injective-enough mixer whose SUM is order-independent.
fn theme_row_hash(slug: &str, name: &str, description: Option<&str>, color: Option<&str>) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for field in [Some(slug), Some(name), description, color] {
        for byte in field.unwrap_or("").as_bytes().iter().copied().chain([0x1f]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash as i64
}

/// The whole-registry [`ThemePrint`] (one small scan of a personal-scale
/// table, run only on a `data_version` bump).
fn scan_theme_print(conn: &Connection) -> ThemePrint {
    let mut print = ThemePrint::default();
    let Ok(mut stmt) = conn.prepare("SELECT slug, name, description, color FROM themes") else {
        return print;
    };
    let Ok(rows) = stmt.query_map((), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    }) else {
        return print;
    };
    for (slug, name, description, color) in rows.flatten() {
        print.count += 1;
        print.mass = print.mass.wrapping_add(theme_row_hash(
            &slug,
            &name,
            description.as_deref(),
            color.as_deref(),
        ));
    }
    print
}

/// The whole-board order fingerprint (TCK-0080): one order-SENSITIVE i64
/// mass over the open columns' `(position, id, card_rank)` triples. The
/// scan walks the canonical column order (SPEC §4.1 status order, then
/// `card_rank, created_at, id`), so each triple's hash mixes its 0-based position —
/// the same set of cards in a different order produces a different mass,
/// which a plain order-independent sum could never see.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct BoardPrint {
    mass: i64,
}

/// FNV-1a 64 over one card's `(position, id, rank)` triple (the same
/// cheap mixer the theme mass uses). Not a hash contract — an
/// injective-enough aggregate input.
fn board_pair_hash(position: usize, id: &str, rank: Option<&str>) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let fields: [Option<&str>; 3] = [Some(&position.to_string()), Some(id), rank.or(Some("-"))];
    for field in fields {
        for byte in field.unwrap_or("").as_bytes().iter().copied().chain([0x1f]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash as i64
}

/// The whole-registry [`BoardPrint`] (one small ordered scan of a
/// personal-scale table, run only on a `data_version` bump).
fn scan_board_print(conn: &Connection) -> BoardPrint {
    let mut print = BoardPrint::default();
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, card_rank FROM tickets WHERE deleted_at IS NULL \
         AND status IN ('idea','backlog','todo','doing') \
         ORDER BY CASE status WHEN 'idea' THEN 0 WHEN 'backlog' THEN 1 WHEN 'todo' THEN 2 \
         ELSE 3 END, card_rank, created_at, id",
    ) else {
        return print;
    };
    let Ok(rows) = stmt.query_map((), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
    }) else {
        return print;
    };
    for (position, (id, rank)) in rows.flatten().enumerate() {
        print.mass = print
            .mass
            .wrapping_add(board_pair_hash(position, &id, rank.as_deref()));
    }
    print
}

/// The work streams' fingerprint (TCK-0138): FNV-1a 64 over every row of
/// their three tables in a fixed order (streams by position, edges, items
/// by stream and position) — any set, clear, claim or release moves it.
/// A missing table (never on a migrated database) reads as no streams.
fn scan_streams_print(conn: &Connection) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |field: &str| {
        for byte in field.as_bytes().iter().copied().chain([0x1f]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for sql in [
        "SELECT name, CAST(position AS TEXT), COALESCE(claimed_by, ''), COALESCE(claimed_at, '') \
         FROM plan_streams ORDER BY position, name",
        "SELECT stream, \"after\", '', '' FROM plan_stream_after ORDER BY stream, \"after\"",
        "SELECT stream, CAST(position AS TEXT), ticket_id, '' FROM plan_items \
         ORDER BY stream, position",
    ] {
        mix("\u{1e}");
        let Ok(mut stmt) = conn.prepare(sql) else {
            continue;
        };
        let Ok(rows) = stmt.query_map((), |row| {
            Ok([
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ])
        }) else {
            continue;
        };
        for row in rows.flatten() {
            for field in &row {
                mix(field);
            }
        }
    }
    hash
}

/// The change marks' fingerprint (TCK-sscm): a hash of every row. Two marks
/// can share a second, so the state counts.
fn scan_marks_print(conn: &Connection) -> i64 {
    let Ok(mut stmt) = conn.prepare("SELECT reader, at, state FROM change_marks ORDER BY reader")
    else {
        return 0;
    };
    let Ok(rows) = stmt.query_map((), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    }) else {
        return 0;
    };
    let mut hash = std::hash::DefaultHasher::new();
    for row in rows.flatten() {
        std::hash::Hash::hash(&row, &mut hash);
    }
    // Compared within this process only.
    std::hash::Hasher::finish(&hash) as i64
}

/// What an index write moves, and the one thing beside it that every ticket
/// write moves (TCK-1qaa).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IndexPrint {
    /// A hash of `embeddings_state`.
    index: u64,
    /// The sum of the tickets' `modified_at`.
    modified: i64,
}

impl IndexPrint {
    /// Whether the index moved and no ticket was touched: the commits in
    /// between were the indexer's. A ticket changed and changed back leaves
    /// its revision, but not its time.
    fn only_indexed(self, before: IndexPrint) -> bool {
        self.index != before.index && self.modified == before.modified
    }
}

/// No index tables and empty ones are two states: creating them is a commit.
fn scan_index_print(conn: &Connection) -> IndexPrint {
    let mut hash = std::hash::DefaultHasher::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT ticket, embedded_revision, model_sha, embedded_at FROM embeddings_state \
         ORDER BY ticket",
    ) {
        std::hash::Hash::hash(&true, &mut hash);
        let rows = stmt.query_map((), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        });
        for row in rows.into_iter().flatten().flatten() {
            std::hash::Hash::hash(&row, &mut hash);
        }
    }
    IndexPrint {
        // Compared within this process only.
        index: std::hash::Hasher::finish(&hash),
        modified: conn
            .query_row(
                "SELECT COALESCE(SUM(CAST(strftime('%s', modified_at) AS INTEGER)), 0) \
                 FROM tickets",
                (),
                |row| row.get(0),
            )
            .unwrap_or(0),
    }
}

/// The per-ticket link fingerprint (TCK-0031, same finding): each edge of
/// `blocks`/`related` contributes to BOTH endpoints, so the print counts
/// every rowid touching the ticket plus the max rowid. Add/remove are the
/// only link mutations and both move at least one dimension (a remove
/// drops the count; an add raises the max rowid — and when it does not,
/// the count rose). Residue (documented): add-then-remove of the SAME
/// edge inside one 250 ms window nets to an identical print — a true
/// no-op — and stays silent; the per-ticket aggregate cannot name the
/// other endpoint, so the client refetches the ticket family.
///
/// TCK-0116: the `parents` table contributes a separate order-independent
/// mass (FNV-1a over each `(child, parent)` pair, summed into BOTH
/// endpoints' prints) instead of rowids — a parent REPLACE is an in-place
/// update of the child's row (same rowid, same count), which only a
/// content-derived term can see. The old parent, the new parent and the
/// child all move.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct LinkPrint {
    edges: i64,
    max_rowid: i64,
    parent_mass: i64,
}

impl LinkPrint {
    /// Any movement at all is a link change (see the struct docs for why
    /// count+max is sufficient for the add/remove-only mutation set).
    fn changed(&self, old: &Self) -> bool {
        self != old
    }
}

/// Every ticket's [`LinkPrint`] over both edge tables (one UNION ALL
/// GROUP BY — small tables, one per `data_version` bump).
fn scan_link_prints(conn: &Connection) -> HashMap<String, LinkPrint> {
    let mut prints = HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT ticket, COUNT(*), COALESCE(MAX(rowid), 0) FROM ( \
           SELECT blocker AS ticket, rowid FROM blocks \
           UNION ALL SELECT blocked AS ticket, rowid FROM blocks \
           UNION ALL SELECT a AS ticket, rowid FROM related \
           UNION ALL SELECT b AS ticket, rowid FROM related \
         ) GROUP BY ticket",
    ) else {
        return prints;
    };
    let Ok(rows) = stmt.query_map((), |row| {
        Ok((
            row.get::<_, String>(0)?,
            LinkPrint {
                edges: row.get(1)?,
                max_rowid: row.get(2)?,
                parent_mass: 0,
            },
        ))
    }) else {
        return prints;
    };
    for (ticket, print) in rows.flatten() {
        prints.insert(ticket, print);
    }
    // TCK-0116: parent edges (see the LinkPrint docs).
    if let Ok(mut stmt) = conn.prepare("SELECT child, parent FROM parents") {
        if let Ok(rows) = stmt.query_map((), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) {
            for (child, parent) in rows.flatten() {
                let mass = parent_pair_hash(&child, &parent);
                for ticket in [child, parent] {
                    let print = prints.entry(ticket).or_default();
                    print.parent_mass = print.parent_mass.wrapping_add(mass);
                }
            }
        }
    }
    prints
}

/// FNV-1a 64 over one `(child, parent)` pair (the [`LinkPrint`] parent
/// mass contribution) — the [`theme_row_hash`] mixer.
fn parent_pair_hash(child: &str, parent: &str) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in child
        .as_bytes()
        .iter()
        .copied()
        .chain([0x1f])
        .chain(parent.as_bytes().iter().copied())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash as i64
}

/// The per-ticket comment fingerprints over one rowid range
/// (`after < rowid <= before`; `after = 0` means "from the beginning"):
/// one GROUP BY query, run only on a `data_version` bump. The DIFF range
/// ends at the old watermark — new rows are excluded on purpose, because
/// the insert sweep announces them exactly and excluding them keeps a
/// pure insert from dirtying the fingerprint (API parity: no second,
/// row-less event after the in-process `created` twin). The SAME query
/// over the sweep range (`watermark < rowid <= next`) is the baseline
/// SEED (see [`seed_comment_prints`]): its aggregates fold into the
/// stored prints so the next diff already includes the announced rows.
fn scan_comment_prints(
    conn: &Connection,
    after: i64,
    before: i64,
) -> HashMap<String, CommentPrint> {
    let mut prints = HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT ticket, COUNT(*), COALESCE(MAX(rowid), 0), \
         COALESCE(SUM(LENGTH(text)), 0), COALESCE(SUM(status = 'closed'), 0), \
         COALESCE(SUM(deleted_at IS NOT NULL), 0) \
         FROM comments WHERE rowid > ?1 AND rowid <= ?2 GROUP BY ticket",
    ) else {
        return prints;
    };
    let Ok(rows) = stmt.query_map([after, before], |row| {
        Ok((
            row.get::<_, String>(0)?,
            CommentPrint {
                count: row.get(1)?,
                max_rowid: row.get(2)?,
                text_len: row.get(3)?,
                closed: row.get(4)?,
                removed: row.get(5)?,
            },
        ))
    }) else {
        return prints;
    };
    for (ticket, print) in rows.flatten() {
        prints.insert(ticket, print);
    }
    prints
}

/// Fold the sweep range's per-ticket aggregates into the scan's print
/// map — the baseline seeding that keeps the stored prints level with
/// the watermark the same pass advanced: tickets whose FIRST rows were
/// just swept gain their baseline entry here (their next mutation diffs
/// against it instead of being swallowed as the "new" baseline), and
/// tickets with older rows absorb the new mass (a later forced re-scan
/// cannot echo the inserts as a phantom `updated`). Returns each
/// ticket's POST-INSERT flip kinds (see [`CommentPrint::seed_kinds`]):
/// a swept row mutated between its insert and this scan announces the
/// mutation here instead of losing it into the fresh baseline.
fn seed_comment_prints(
    prints: &mut HashMap<String, CommentPrint>,
    conn: &Connection,
    after: i64,
    before: i64,
) -> Vec<(String, Vec<&'static str>)> {
    let mut flips = Vec::new();
    for (ticket, seed) in scan_comment_prints(conn, after, before) {
        let kinds = seed.seed_kinds();
        if !kinds.is_empty() {
            flips.push((ticket.clone(), kinds));
        }
        match prints.get_mut(&ticket) {
            Some(print) => print.absorb(seed),
            None => {
                prints.insert(ticket, seed);
            }
        }
    }
    flips
}

/// [`scan_comment_prints`] for the questions table (the answer-text
/// mass counts `answer_text`, NULL before the first answer).
fn scan_question_prints(
    conn: &Connection,
    after: i64,
    before: i64,
) -> HashMap<String, QuestionPrint> {
    let mut prints = HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT ticket, COUNT(*), COALESCE(MAX(rowid), 0), \
         COALESCE(SUM(status = 'answered'), 0), COALESCE(SUM(status = 'resolved'), 0), \
         COALESCE(SUM(LENGTH(COALESCE(answer_text, ''))), 0), \
         COALESCE(SUM(CAST(strftime('%s', revised_at) AS INTEGER)), 0), \
         COALESCE(SUM(CAST(strftime('%s', edited_at) AS INTEGER)), 0), \
         COALESCE(SUM(answer_text IS NOT NULL), 0), \
         COALESCE(SUM(clarify_at IS NOT NULL), 0), \
         COALESCE(SUM(CAST(strftime('%s', clarify_at) AS INTEGER)), 0) \
         FROM questions WHERE rowid > ?1 AND rowid <= ?2 GROUP BY ticket",
    ) else {
        return prints;
    };
    let Ok(rows) = stmt.query_map([after, before], |row| {
        Ok((
            row.get::<_, String>(0)?,
            QuestionPrint {
                count: row.get(1)?,
                max_rowid: row.get(2)?,
                answered: row.get(3)?,
                resolved: row.get(4)?,
                approved: 0,
                answer_len: row.get(5)?,
                revised: row.get(6)?,
                edited: row.get(7)?,
                approved_mass: 0,
                answers: row.get(8)?,
                flagged: row.get(9)?,
                clarify: row.get(10)?,
            },
        ))
    }) else {
        return prints;
    };
    for (ticket, print) in rows.flatten() {
        prints.insert(ticket, print);
    }
    prints
}

/// [`seed_comment_prints`] for questions (the seeding range's approved
/// counts are merged over the same bounds, disjoint from the diff
/// range's — the absorbed counts add exactly once). Returns each
/// ticket's POST-INSERT flip kinds (see [`QuestionPrint::seed_kinds`]).
fn seed_question_prints(
    prints: &mut HashMap<String, QuestionPrint>,
    conn: &Connection,
    after: i64,
    before: i64,
) -> Vec<(String, Vec<&'static str>)> {
    let mut seeds = scan_question_prints(conn, after, before);
    merge_approved_counts(conn, &mut seeds, after, before);
    let mut flips = Vec::new();
    for (ticket, seed) in seeds {
        let kinds = seed.seed_kinds();
        if !kinds.is_empty() {
            flips.push((ticket.clone(), kinds));
        }
        match prints.get_mut(&ticket) {
            Some(print) => print.absorb(seed),
            None => {
                prints.insert(ticket, seed);
            }
        }
    }
    flips
}

/// Fold the approved-suggestion counts into the question prints (one
/// more GROUP BY over `suggestions`, bounded to the same rowid range):
/// `question approve` flips an `approved` flag without moving anything
/// the questions aggregates count — unless the question was open, in
/// which case it also sets `answered`, and the delta ranks the approval
/// the specific cause.
fn merge_approved_counts(
    conn: &Connection,
    prints: &mut HashMap<String, QuestionPrint>,
    after: i64,
    before: i64,
) {
    let Ok(mut stmt) = conn.prepare(
        "SELECT q.ticket, COUNT(*), SUM(s.idx + 1) FROM suggestions s \
         JOIN questions q ON q.id = s.question \
         WHERE s.approved = 1 AND q.rowid > ?1 AND q.rowid <= ?2 GROUP BY q.ticket",
    ) else {
        return;
    };
    let Ok(rows) = stmt.query_map([after, before], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ))
    }) else {
        return;
    };
    for (ticket, approved, mass) in rows.flatten() {
        if let Some(print) = prints.get_mut(&ticket) {
            print.approved = approved;
            // TCK-6cbv: the positions, so a switch is visible.
            print.approved_mass = mass;
        }
    }
}

/// Whether the ring already carries the in-process twin of a candidate
/// synthetic event. Task twins match on (id, revision, kind) — a purge
/// carries no revision — with one lenient case: a `created` candidate is
/// covered by ANY task event for the id, because the first reconcile
/// after several rapid in-process mutations sees only the final state
/// (its revision differs from the ring's `created` twin, but the
/// in-process path has already announced the row — a second `created`
/// would be noise). Child (comment/question) twins match on identity
/// alone; the per-ticket fingerprint synthetics carry no row id, so they
/// match on (type, kind, ticket) against ring events YOUNGER than the
/// relevant floor — and the floor is per CLASS: an ID-CARRYING twin (the
/// in-process emit, the twin this dedupe exists for) answers to `since`,
/// the phase-1 vintage of the scanned world, while a PRIOR SCAN'S OWN
/// id-less synthetic answers to `synthetic_seq`, the post-emission floor
/// (an older id-less twin announced a delta an earlier scan already
/// consumed into its baselines, and suppressing on it would hide the
/// next same-kind delta of the same ticket).
fn ring_covers_change(
    ring: &VecDeque<SequencedChange>,
    change: &Change,
    since: u64,
    synthetic_seq: u64,
) -> bool {
    match change.ty {
        ChangeType::Task => ring.iter().any(|event| {
            event.change.ty == ChangeType::Task
                && event.change.id == change.id
                && (change.kind == "created"
                    || (event.change.kind == change.kind
                        && event.change.rev == change.rev
                        && event.seq > since))
        }),
        ChangeType::Comment
        | ChangeType::Question
        | ChangeType::Theme
        | ChangeType::Link
        | ChangeType::Stream
        | ChangeType::Changes => {
            if change.id.is_empty() {
                ring.iter().any(|event| {
                    let floor = if event.change.id.is_empty() {
                        synthetic_seq
                    } else {
                        since
                    };
                    event.seq > floor
                        && event.change.ty == change.ty
                        && event.change.kind == change.kind
                        && event.change.ticket == change.ticket
                })
            } else {
                ring.iter().any(|event| {
                    event.change.ty == change.ty
                        && event.change.kind == change.kind
                        && event.change.id == change.id
                })
            }
        }
        _ => false,
    }
}

/// The connection's `PRAGMA data_version` (`None` — logged — when the
/// read fails: the tick is skipped).
fn read_data_version(conn: &Connection) -> Option<i32> {
    match conn.query_row("PRAGMA data_version", (), |row| row.get(0)) {
        Ok(version) => Some(version),
        Err(err) => {
            tracing::warn!("cannot read data_version, skipping this tick: {err}");
            None
        }
    }
}

/// Allocate the next event seq from the `counters` table (the
/// `Store::next_id` transaction shape; the row is created on first use —
/// no schema migration, ids persist across restarts).
fn allocate_seq(conn: &mut Connection) -> Result<u64, TicketError> {
    conn.execute("BEGIN IMMEDIATE", ())?;
    let result = (|| {
        conn.execute(
            "INSERT INTO counters(name, value) VALUES (?1, 0) ON CONFLICT DO NOTHING",
            params![EVENT_COUNTER],
        )?;
        conn.query_row(
            "UPDATE counters SET value = value + 1 WHERE name = ?1 RETURNING value",
            params![EVENT_COUNTER],
            |row| row.get::<_, i64>(0),
        )
    })();
    match result {
        Ok(seq) => {
            conn.execute("COMMIT", ())?;
            Ok(seq as u64)
        }
        Err(err) => {
            let _ = conn.execute("ROLLBACK", ());
            Err(err.into())
        }
    }
}

/// The watcher: one task per hub, ticking every [`WATCH_TICK`] on the
/// blocking pool (the queries are sync rusqlite; the async workers never
/// touch SQLite). Runs until the process exits with the runtime.
fn spawn_watcher(hub: Arc<EventHub>) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(WATCH_TICK);
        loop {
            ticker.tick().await;
            let tick_hub = Arc::clone(&hub);
            let _ = tokio::task::spawn_blocking(move || tick_hub.poll_external_changes()).await;
        }
    });
}

// --- the endpoint ---------------------------------------------------------------

/// `GET /api/projects/{code}/events`: the per-project SSE
/// feed. Headers per the spec (`text/event-stream` from the responder,
/// `Cache-Control: no-cache` added here), a `hello` with the snapshot
/// tag + fallback contract, `Last-Event-ID` ring replay + forced
/// reconcile, live broadcast forwarding with lag→`gap`, and a clean end
/// on server shutdown.
pub(super) async fn events_endpoint(
    State(state): State<AppState>,
    super::api::ProjectPath(project): super::api::ProjectPath,
    headers: HeaderMap,
) -> Response {
    let (root, shortcode, start, doc_log) = {
        let resolved = project
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (
            resolved.root.clone(),
            resolved.shortcode.clone(),
            crate::mirror::checkout::probe(&resolved),
            Places::of(&resolved)
                .ok()
                .map(|places| DocLogWatch::new(places.log())),
        )
    };
    let mirror = MirrorWatch::new(Arc::clone(&project), start);
    let hub = match ensure_hub(&root, Some(mirror), doc_log) {
        Ok(hub) => hub,
        Err(err) => return super::api::error_response(err),
    };

    // Subscribe FIRST, snapshot the ring SECOND: events landing between
    // the two exist in both, and the event stream's seq floor (`last_sent`)
    // suppresses the duplicate copy. One `latest_seq` read serves both
    // the hello id and the fresh-client floor (an event landing between
    // two reads could otherwise strand itself above the resume point).
    let rx = hub.subscribe();
    let snapshot = hub.snapshot_tag();
    let last_event_id = last_event_id(&headers);
    let (last_sent, mut pending): (u64, VecDeque<SseEvent>) = match last_event_id {
        // Reconnect: replay the ring after the client's id, flag an
        // honest gap whenever the ring cannot cover that id (underflow,
        // a future id, a restart reset), and force the reconcile sweep
        // (covers everything older than the ring). The sweep sleeps the
        // commit↦emit grace, so it rides the blocking pool like every
        // other sync store touch.
        Some(resume) => {
            // A future id (a crafted value, or a database restored with
            // a higher counter) would floor-silence the event stream forever:
            // clamp it to the newest allocated seq and say so.
            let newest = hub.newest_seq();
            let (resume, ahead) = if resume > newest {
                (newest, true)
            } else {
                (resume, false)
            };
            let replay = hub.ring_after(resume);
            let mut frames: VecDeque<SseEvent> = replay
                .iter()
                .map(|event| frame_for(event.seq, &event.change))
                .collect();
            if hub.ring_oldest() > resume.saturating_add(1) {
                frames.push_front(gap_frame(GapReason::Underflow));
            } else if (replay.is_empty() && resume < newest)
                || (resume > 0 && resume <= hub.boot_seq)
            {
                // Continuity break: the ring is empty but seqs up to
                // `newest` were allocated (a server restart or hub reset
                // wiped the in-memory history) — the resume point cannot
                // be replayed; refetch. TCK-wjqn: so is a resume AT a
                // pre-boot seq — the client saw every event, but writes
                // made while no hub watched (server down) are inside this
                // hub's boot snapshot and never announced. Id 0 is the
                // hello this hub hands a fresh client on an empty ring,
                // so it stays continuous here (the residue: a restart of
                // a project that never allocated an event cannot tell).
                frames.push_front(gap_frame(GapReason::Reset));
            }
            if ahead {
                frames.push_front(gap_frame(GapReason::Ahead));
            }
            let sweep_hub = Arc::clone(&hub);
            let _ = tokio::task::spawn_blocking(move || sweep_hub.reconcile_now()).await;
            (reconnect_floor(resume, &replay), frames)
        }
        // Fresh client: hello only; everything already in the ring is
        // pre-connect state the client fetches on mount.
        None => (hub.latest_seq(), VecDeque::new()),
    };

    // The hello frame (id = the connect-time seq floor, so an automatic
    // EventSource reconnect resumes exactly after it).
    pending.push_front(hello_frame(last_sent, &shortcode, snapshot));

    let shutdown = state.shutdown_signal();
    let stream = stream::unfold(
        StreamState {
            rx,
            shutdown,
            pending,
            last_sent,
        },
        |mut stream_state| async move {
            if let Some(frame) = stream_state.pending.pop_front() {
                return Some((Ok::<_, Infallible>(frame), stream_state));
            }
            loop {
                tokio::select! {
                    // Shutdown ends the event stream cleanly: the body
                    // completes, the connection closes, the drain never
                    // waits on a live SSE client.
                    changed = stream_state.shutdown.changed() => {
                        match changed {
                            Err(_sender_gone) => return None,
                            Ok(()) => {
                                if *stream_state.shutdown.borrow() {
                                    return None;
                                }
                                continue;
                            }
                        }
                    }
                    received = stream_state.rx.recv() => match live_frame(received, &mut stream_state.last_sent) {
                        LiveFrame::End => return None,
                        LiveFrame::Skip => continue,
                        LiveFrame::Frame(frame) => return Some((Ok(frame), stream_state)),
                    },
                }
            }
        },
    );

    sse_response(stream)
}

/// The SSE response both feeds send: heartbeats and `Cache-Control`.
pub(super) fn sse_response<S>(frames: S) -> Response
where
    S: stream::Stream<Item = Result<SseEvent, Infallible>> + Send + 'static,
{
    let mut response = Sse::new(frames)
        .keep_alive(
            KeepAlive::new()
                .interval(heartbeat_from_env())
                .text("ticket"),
        )
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

/// The pull-state of one SSE connection (the `unfold` accumulator).
struct StreamState {
    rx: broadcast::Receiver<SequencedChange>,
    shutdown: tokio::sync::watch::Receiver<bool>,
    pending: VecDeque<SseEvent>,
    last_sent: u64,
}

/// What the live loop does with one broadcast recv result (the pure half
/// of the event stream's select arm — unit-tested because forcing a real
/// receiver lag over loopback would need more events than kernel socket
/// buffers can absorb).
#[derive(Debug)]
enum LiveFrame {
    /// A frame to send.
    Frame(SseEvent),
    /// Suppress (the replayed twin of an already-sent seq).
    Skip,
    /// End the event stream.
    End,
}

fn live_frame(
    received: Result<SequencedChange, broadcast::error::RecvError>,
    last_sent: &mut u64,
) -> LiveFrame {
    match received {
        Ok(event) => {
            if event.seq <= *last_sent {
                LiveFrame::Skip // the replayed twin of this frame
            } else {
                *last_sent = event.seq;
                LiveFrame::Frame(frame_for(event.seq, &event.change))
            }
        }
        // The slow-client contract: no unbounded buffering — a gap event
        // (the client's reconcile nudge: refetch), then the live tail
        // continues from what the channel retained.
        Err(broadcast::error::RecvError::Lagged(missed)) => {
            LiveFrame::Frame(gap_frame(GapReason::Lagged(missed)))
        }
        Err(broadcast::error::RecvError::Closed) => LiveFrame::End,
    }
}

/// The reconnect arm's dedupe floor: replay frames bypass the live
/// loop's `last_sent` update, so a broadcast frame that landed between
/// `subscribe()` and `ring_after()` (it sits in the receiver queue AND
/// in the replay) must raise the floor before the live loop starts —
/// otherwise the client receives it twice (replay + live). The
/// fresh-client arm is immune by construction: its floor IS the
/// `latest_seq()` the subscribe/race window lives below.
fn reconnect_floor(resume: u64, replay: &[SequencedChange]) -> u64 {
    replay.last().map_or(resume, |event| event.seq.max(resume))
}

/// The client's `Last-Event-ID`, when present and numeric (anything else
/// is treated as absent — the reconnect mechanism must never strand a
/// client over a malformed id).
fn last_event_id(headers: &HeaderMap) -> Option<u64> {
    headers
        .get("last-event-id")?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// `$TICKET_SSE_HEARTBEAT_MS` (integration-test hook); default
/// [`HEARTBEAT`]. Unset or unparseable falls back silently.
fn heartbeat_from_env() -> Duration {
    std::env::var("TICKET_SSE_HEARTBEAT_MS")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(HEARTBEAT)
}

/// One SSE frame: `id: <seq>` + `event: <type>` + the JSON payload.
fn frame_for(seq: u64, change: &Change) -> SseEvent {
    SseEvent::default()
        .id(seq.to_string())
        .event(change.ty.as_str())
        .data(change.payload())
}

/// The hello frame: the connect-time snapshot tag and the SPA fallback
/// contract (TCK-0023 consumes it; documented here because the endpoint
/// is this ticket's deliverable).
fn hello_frame(seq: u64, shortcode: &str, snapshot: Option<String>) -> SseEvent {
    let mut map = Map::new();
    map.insert("type".into(), json!("hello"));
    map.insert("project".into(), json!(shortcode));
    match snapshot {
        Some(tag) => {
            map.insert("snapshot".into(), json!(tag));
        }
        None => {
            map.insert("snapshot".into(), Value::Null);
        }
    }
    map.insert(
        "fallback".into(),
        json!({
            "poll_ms": HELLO_FALLBACK_MS,
            "note": "if EventSource stays down, refetch the active view on this cadence",
        }),
    );
    SseEvent::default()
        .id(seq.to_string())
        .event("hello")
        .data(Value::Object(map).to_string())
}

/// Why a `gap` frame was sent — every variant tells the client the same
/// thing (the identity stream may be incomplete; refetch), but the
/// payload names the cause honestly.
pub(super) enum GapReason {
    /// The live channel dropped `missed` frames (slow consumer).
    Lagged(u64),
    /// The replay ring does not reach back to `Last-Event-ID` (the
    /// retained tail still replays after the gap).
    Underflow,
    /// `Last-Event-ID` is ahead of the newest allocated seq — the event stream
    /// resumes from newest instead (a crafted id or a database restored
    /// with a higher counter must not silence it forever).
    Ahead,
    /// The ring cannot continue from `Last-Event-ID` at all: a restart
    /// or reset emptied it while seqs up to the resume point existed.
    Reset,
}

/// The gap frame — the slow/reconnecting client's reconcile nudge: the
/// payload's identity events may be incomplete; refetch. Carries no id,
/// so the client's `Last-Event-ID` stays at its last real event (the
/// reconnect replay covers the ring from there).
pub(super) fn gap_frame(reason: GapReason) -> SseEvent {
    let mut map = Map::new();
    map.insert("type".into(), json!("gap"));
    match reason {
        GapReason::Lagged(missed) => {
            map.insert("missed".into(), json!(missed));
        }
        GapReason::Underflow => {
            map.insert(
                "reason".into(),
                json!("replay buffer does not reach Last-Event-ID"),
            );
        }
        GapReason::Ahead => {
            map.insert(
                "reason".into(),
                json!("Last-Event-ID is ahead of the newest event; resumed from newest"),
            );
        }
        GapReason::Reset => {
            map.insert(
                "reason".into(),
                json!("event history was reset before Last-Event-ID; resume point unverifiable"),
            );
        }
    }
    SseEvent::default()
        .event("gap")
        .data(Value::Object(map).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comments::Anchor;
    use crate::model::TicketStatus;
    use crate::store::{
        ContentTarget, NewAsset, NewBytes, NewQuestion, NewTicket, Store, TicketPatch,
    };

    /// Payloads carry identity, present fields only.
    /// TCK-0106: a reopen announces `reopened` alone — its resolved →
    /// answered flip is the reopen's, not an answer op — and a reopen to
    /// `open` (approval-only question) still announces (the mass moved
    /// even though no status count rose).
    #[test]
    fn question_reopen_delta_is_one_reopened_kind() {
        let resolved = QuestionPrint {
            count: 1,
            max_rowid: 1,
            resolved: 1,
            approved: 1,
            answer_len: 6,
            ..QuestionPrint::default()
        };
        let reopened = QuestionPrint {
            answered: 1,
            resolved: 0,
            approved: 0,
            revised: 1_700_000_000,
            ..resolved
        };
        assert_eq!(reopened.delta_kinds(&resolved), vec!["reopened"]);
        let to_open = QuestionPrint {
            resolved: 0,
            approved: 0,
            answer_len: 0,
            revised: 1_700_000_000,
            ..resolved
        };
        let approval_only = QuestionPrint {
            answer_len: 0,
            ..resolved
        };
        assert_eq!(to_open.delta_kinds(&approval_only), vec!["reopened"]);
        // Reopen then answer inside one window: both announce.
        let reanswered = QuestionPrint {
            answer_len: 9,
            ..reopened
        };
        assert_eq!(
            reanswered.delta_kinds(&resolved),
            vec!["reopened", "answered"]
        );
    }

    /// TCK-sydn: an edit announces `edited` alone — even when it cleared
    /// an approval and sent the question back to open (those counts only
    /// fall, which no other kind reads as an op).
    #[test]
    fn question_edit_delta_is_one_edited_kind() {
        let answered = QuestionPrint {
            count: 1,
            max_rowid: 1,
            answered: 1,
            approved: 1,
            ..QuestionPrint::default()
        };
        let reworded = QuestionPrint {
            edited: 1_700_000_000,
            ..answered
        };
        assert_eq!(reworded.delta_kinds(&answered), vec!["edited"]);
        let cleared = QuestionPrint {
            answered: 0,
            approved: 0,
            edited: 1_700_000_000,
            ..answered
        };
        assert_eq!(cleared.delta_kinds(&answered), vec!["edited"]);
    }

    /// TCK-6cbv: each decision change and clarify op reads as its own
    /// kind; a decision that cleared the flag is not also `unclarified`.
    #[test]
    fn decision_change_and_clarify_deltas() {
        let open = QuestionPrint {
            count: 1,
            max_rowid: 1,
            ..QuestionPrint::default()
        };
        let one = QuestionPrint {
            answered: 1,
            approved: 1,
            approved_mass: 1,
            ..open
        };
        let switched = QuestionPrint {
            approved_mass: 2,
            ..one
        };
        assert_eq!(switched.delta_kinds(&one), vec!["approved"]);
        assert_eq!(open.delta_kinds(&one), vec!["unapproved"]);
        let answered = QuestionPrint {
            answered: 1,
            answers: 1,
            answer_len: 5,
            ..open
        };
        assert_eq!(answered.delta_kinds(&open), vec!["answered"]);
        assert_eq!(open.delta_kinds(&answered), vec!["unanswered"]);
        let flagged = QuestionPrint {
            flagged: 1,
            clarify: 1_700_000_000,
            ..open
        };
        assert_eq!(flagged.delta_kinds(&open), vec!["clarified"]);
        let replaced = QuestionPrint {
            clarify: 1_700_000_100,
            ..flagged
        };
        assert_eq!(replaced.delta_kinds(&flagged), vec!["clarified"]);
        assert_eq!(open.delta_kinds(&flagged), vec!["unclarified"]);
        let decided = QuestionPrint {
            answered: 1,
            approved: 1,
            approved_mass: 1,
            ..open
        };
        assert_eq!(decided.delta_kinds(&flagged), vec!["approved"]);
        let edited = QuestionPrint {
            edited: 1_700_000_200,
            ..open
        };
        assert_eq!(edited.delta_kinds(&flagged), vec!["edited"]);
    }

    #[test]
    fn change_payloads_carry_identity_not_content() {
        let store = Store::open(tempfile::tempdir().expect("tempdir").path()).expect("store");
        let ticket = store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: "t".into(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("ticket");
        let task = Change::task("created", &ticket);
        let payload: Value = serde_json::from_str(&task.payload()).expect("payload json");
        assert_eq!(payload["type"], "task");
        assert_eq!(payload["id"], ticket.id.as_str());
        assert_eq!(payload["kind"], "created");
        assert_eq!(payload["rev"], ticket.revision.as_str());

        let comment = Change::comment("deleted", "c-000123", "TCK-0042");
        let payload: Value = serde_json::from_str(&comment.payload()).expect("payload json");
        assert_eq!(payload["type"], "comment");
        assert_eq!(payload["ticket"], "TCK-0042");
        assert!(payload.get("rev").is_none());

        let sync = Change::sync(1, 2, 3);
        let payload: Value = serde_json::from_str(&sync.payload()).expect("json");
        assert_eq!(payload["summary"]["conflicts"], 1);
        assert_eq!(payload["summary"]["missing"], 2);
        assert_eq!(payload["summary"]["extra"], 3);
    }

    /// The emit hook without an installed registry is a silent no-op (the
    /// CLI's steady state): any resolved handle works, only `root` is
    /// read.
    #[test]
    fn emit_without_a_registry_is_a_noop() {
        if HUBS.get().is_some() {
            return; // another test in this process installed it
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let resolved = ResolvedProject {
            shortcode: "TCK".into(),
            root: dir.path().to_path_buf(),
            task_dir: dir.path().join("docs/tasks"),
            store: Store::open(dir.path()).expect("store"),
            via_worktree: None,
            actor: crate::actor::ActorSource::Fixed(None),
        };
        emit(&resolved, Change::theme("created", "x"));
    }

    /// TCK-se8t: a pull landing while a watcher tick runs (the ref moves
    /// and the pulled `ticket.md` appears after the pre-flight read the
    /// probe) is acted on by the next tick — the watcher records the probe
    /// its pre-flight acted on, not a fresh one taken after it.
    #[test]
    fn a_head_move_landing_mid_tick_is_acted_on_next_tick() {
        const SHA_A: &str = "1111111111111111111111111111111111111111";
        const SHA_B: &str = "2222222222222222222222222222222222222222";
        fn fabricate_head(root: &Path, sha: &str) {
            let heads = root.join(".git/refs/heads");
            std::fs::create_dir_all(&heads).expect("refs dir");
            std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").expect("HEAD");
            std::fs::write(heads.join("main"), format!("{sha}\n")).expect("ref");
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let resolved = ResolvedProject {
            shortcode: "TCK".into(),
            root: root.clone(),
            task_dir: root.join("docs/tasks"),
            store: Store::open(&root).expect("store"),
            via_worktree: None,
            actor: crate::actor::ActorSource::Fixed(None),
        };
        let ticket = resolved
            .store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: "Already here".into(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("ticket");
        crate::mirror::regenerate_ticket(&resolved, &ticket.id).expect("mirror");
        fabricate_head(&root, SHA_A);
        // First sight: the fingerprint and the task-dir mtime are recorded.
        crate::mirror::checkout::watch_tick(&resolved).expect("first sight");
        let start = crate::mirror::checkout::probe(&resolved);
        let source = std::fs::read_dir(&resolved.task_dir)
            .expect("task dir")
            .flatten()
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{}-", ticket.id))
            })
            .expect("ticket dir")
            .path();
        let pulled = "TCK-p0zq";
        let target = resolved.task_dir.join(format!("{pulled}-Pulled_In"));
        let md = std::fs::read_to_string(source.join("ticket.md"))
            .expect("ticket.md")
            .replace(ticket.id.as_str(), pulled)
            .replace("title: Already here", "title: Pulled in");
        let history = source.join("history.log");
        let mut hub = EventHub::new(&root).expect("hub");
        hub.mirror = Some(MirrorWatch::new(Arc::new(Mutex::new(resolved)), start));

        // "The pull", part one: the new directory (the task-dir mtime moves).
        std::fs::create_dir_all(&target).expect("pulled dir");
        // Part two lands mid-tick: HEAD advances, the ticket's files appear.
        let (hook_root, hook_target) = (root.clone(), target.clone());
        AFTER_WATCH_TICK.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                fabricate_head(&hook_root, SHA_B);
                std::fs::write(hook_target.join("ticket.md"), md).expect("write ticket.md");
                std::fs::copy(&history, hook_target.join("history.log")).expect("history.log");
            }));
        });
        let created = |hub: &EventHub| {
            hub.ring_after(0).iter().any(|event| {
                event.change.ty == ChangeType::Task
                    && event.change.kind == "created"
                    && event.change.id == pulled
            })
        };
        hub.poll_external_changes();
        assert!(
            AFTER_WATCH_TICK.with(|slot| slot.borrow().is_none()),
            "the first tick ran the pre-flight"
        );
        assert!(!created(&hub), "nothing to adopt before the pull landed");
        hub.poll_external_changes();
        assert!(
            created(&hub),
            "the next tick adopts the pulled ticket: {:?}",
            hub.ring_after(0)
                .iter()
                .map(|event| event.change.payload())
                .collect::<Vec<_>>()
        );
    }

    /// Seq allocation persists across hub lifetimes (restart-safe ids)
    /// and never touches the seeded counters' rows.
    #[test]
    fn seq_allocation_persists_across_hub_instances() {
        let dir = tempfile::tempdir().expect("tempdir");
        Store::open(dir.path()).expect("store");
        let hub = EventHub::new(dir.path()).expect("hub");
        hub.emit(Change::theme("created", "a"));
        hub.emit(Change::theme("deleted", "a"));
        assert_eq!(hub.latest_seq(), 2);
        assert_eq!(hub.ring_after(0).len(), 2);
        drop(hub);
        // A "restart": the new hub resumes the counter, does not re-emit
        // seq 1.
        let hub = EventHub::new(dir.path()).expect("hub");
        assert_eq!(hub.latest_seq(), 0);
        hub.emit(Change::theme("created", "b"));
        assert_eq!(hub.ring_after(0)[0].seq, 3);
        // The seeded counters are untouched; the event row exists once.
        let conn =
            Connection::open(dir.path().join(TICKET_DIR_NAME).join(TICKET_DB_FILE)).expect("conn");
        let names: Vec<String> = conn
            .prepare("SELECT name FROM counters ORDER BY name")
            .expect("stmt")
            .query_map([], |row| row.get(0))
            .expect("rows")
            .flatten()
            .collect();
        assert!(names.contains(&"event".to_string()));
        assert!(names.contains(&"ticket".to_string()));
    }

    /// The ring evicts oldest beyond capacity and `ring_after` slices.
    #[test]
    fn ring_evicts_beyond_capacity() {
        let dir = tempfile::tempdir().expect("tempdir");
        Store::open(dir.path()).expect("store");
        let hub = EventHub::new(dir.path()).expect("hub");
        for index in 0..(RING_CAPACITY as u64 + 10) {
            hub.emit(Change::theme("created", &index.to_string()));
        }
        assert_eq!(hub.ring_after(0).len(), RING_CAPACITY);
        assert_eq!(hub.ring_oldest(), 11);
        let tail = hub.ring_after(RING_CAPACITY as u64);
        assert_eq!(tail.len(), 10);
        assert_eq!(tail.last().expect("newest").seq, RING_CAPACITY as u64 + 10);
    }

    /// Ring dedupe: the in-process twin suppresses the synthetic (task
    /// twins match id + revision + kind; child twins match identity).
    #[test]
    fn ring_dedupe_matches_identity() {
        let dir = tempfile::tempdir().expect("tempdir");
        Store::open(dir.path()).expect("store");
        let hub = EventHub::new(dir.path()).expect("hub");
        hub.emit(Change::task_synthetic(
            "TCK-0001".into(),
            "abc".into(),
            "deleted",
        ));
        {
            let inner = hub
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            assert!(ring_covers_change(
                &inner.ring,
                &Change::task_synthetic("TCK-0001".into(), "abc".into(), "deleted"),
                0,
                0,
            ));
            // Same row, different kind (an update after the delete is
            // impossible, but the match must stay exact anyway).
            assert!(!ring_covers_change(
                &inner.ring,
                &Change::task_synthetic("TCK-0001".into(), "abc".into(), "updated"),
                0,
                0,
            ));
            // Different revision: a genuinely new state.
            assert!(!ring_covers_change(
                &inner.ring,
                &Change::task_synthetic("TCK-0001".into(), "abd".into(), "deleted"),
                0,
                0,
            ));
            // A purge twin carries no revision — it never matches a
            // revision-carrying twin of the same id.
            assert!(!ring_covers_change(
                &inner.ring,
                &Change::task_purged("TCK-0001"),
                0,
                0,
            ));
        }
        hub.emit(Change::task_purged("TCK-0002"));
        hub.emit(Change::comment("created", "c-000001", "TCK-0001"));
        // An in-process twin (id-carrying) of a mutation, then a prior
        // scan's own id-less synthetic of the same kind — the two floor
        // classes. First the twin alone (seq 4):
        hub.emit(Change::question("resolved", "q-000001", "TCK-0001"));
        let inner = hub
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // The twin suppresses the id-less candidate while it is YOUNGER
        // than the scanned world's vintage (the grace case)…
        assert!(ring_covers_change(
            &inner.ring,
            &Change::question_synthetic("resolved", "TCK-0001"),
            3,
            0
        ));
        // …but an OLDER twin announced a delta an earlier scan consumed.
        assert!(!ring_covers_change(
            &inner.ring,
            &Change::question_synthetic("resolved", "TCK-0001"),
            4,
            0
        ));
        drop(inner);
        // Then the prior scan's own id-less synthetic joins (seq 5): at
        // or below the post-emission floor it no longer covers — the
        // NEXT same-kind delta of the same ticket is genuinely new
        // (TCK-0027 Run 2 F1)…
        hub.emit(Change::question_synthetic("resolved", "TCK-0001"));
        let inner = hub
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(!ring_covers_change(
            &inner.ring,
            &Change::question_synthetic("resolved", "TCK-0001"),
            4,
            5
        ));
        // …while above it stays covered (the concurrent-reconcile view).
        assert!(ring_covers_change(
            &inner.ring,
            &Change::question_synthetic("resolved", "TCK-0001"),
            3,
            4
        ));
        // And the id-carrying identity match is floor-independent.
        assert!(ring_covers_change(
            &inner.ring,
            &Change::task_purged("TCK-0002"),
            0,
            0,
        ));
        assert!(ring_covers_change(
            &inner.ring,
            &Change::comment("created", "c-000001", "TCK-0001"),
            0,
            0,
        ));
        assert!(!ring_covers_change(
            &inner.ring,
            &Change::comment("deleted", "c-000001", "TCK-0001"),
            0,
            0,
        ));
    }

    /// TCK-33rh: the asset aggregate moves with the version alone — bytes
    /// replaced and put back between two scans.
    #[test]
    fn the_asset_fingerprint_moves_with_the_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let ticket = store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: "t".into(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("ticket");
        let bytes = |sha256: &'static str| NewBytes {
            mime: "text/plain",
            size: 1,
            sha256,
            path: "assets/a.txt",
        };
        let first = bytes("aa");
        let asset = store
            .add_asset(
                &ticket.id,
                NewAsset {
                    filename: "a.txt".into(),
                    mime: first.mime.into(),
                    size: first.size,
                    sha256: first.sha256.into(),
                    caption: None,
                },
            )
            .expect("asset");
        let conn =
            Connection::open(dir.path().join(TICKET_DIR_NAME).join(TICKET_DB_FILE)).expect("conn");
        let before = scan_asset_prints(&conn)[&ticket.id];
        for bytes in [bytes("bb"), first] {
            store
                .replace_asset(&ticket.id, &asset.id, &bytes)
                .expect("replace");
        }
        assert!(scan_asset_prints(&conn)[&ticket.id].changed(&before));
    }

    /// External (other-connection) comment/question MUTATIONS surface as
    /// per-ticket synthetics with the op's kind — exactly one event per
    /// op, no row id — while a pure insert still announces exactly one
    /// `created` WITH the row id, and an in-process twin suppresses the
    /// synthetic for the same op (API parity).
    #[test]
    fn child_fingerprints_surface_external_mutations() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let ticket = store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: "t".into(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("ticket");
        store
            .set_ticket_content(&ticket.id, ContentTarget::Desc, "hello line\n")
            .expect("desc");
        let from = Anchor::parse("L1-C1").expect("from");
        let to = Anchor::parse("L1-C5").expect("to");
        let (comment, _) = store
            .add_comment(
                &ticket.id,
                ContentTarget::Desc,
                from,
                to,
                None,
                "original note",
            )
            .expect("comment");
        let questions = store
            .add_questions(
                &ticket.id,
                &[NewQuestion {
                    body: crate::discussion::QuestionBody::plain(
                        "ship it?".into(),
                        vec!["yes".into(), "no".into()],
                    ),
                }],
            )
            .expect("questions");
        let question = &questions[0].question;
        // The hub's boot snapshot covers the rows above; everything the
        // store writes from here on is "external" (another connection).
        let hub = EventHub::new(dir.path()).expect("hub");

        // One op per forced reconcile: exactly one event, the op's kind,
        // the ticket named, no row id (aggregates cannot name one).
        let mut before = hub.latest_seq();
        store
            .edit_comment(&ticket.id, &comment.id, "edited, rather longer note")
            .expect("edit");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1, "one event for an external comment edit");
        assert_eq!(events[0].change.ty, ChangeType::Comment);
        assert_eq!(events[0].change.kind, "updated");
        assert_eq!(events[0].change.ticket.as_deref(), Some(ticket.id.as_str()));
        assert!(events[0].change.id.is_empty());

        before = hub.latest_seq();
        store
            .set_comment_status(&ticket.id, &comment.id, false)
            .expect("close");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.kind, "closed");

        before = hub.latest_seq();
        store
            .set_comment_status(&ticket.id, &comment.id, true)
            .expect("reopen");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.kind, "reopened");

        before = hub.latest_seq();
        store
            .remove_comment(&ticket.id, &comment.id)
            .expect("remove");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.kind, "deleted");

        before = hub.latest_seq();
        store
            .answer_question(&ticket.id, &question.id, "yes, after review")
            .expect("answer");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1, "one event for an external answer");
        assert_eq!(events[0].change.ty, ChangeType::Question);
        assert_eq!(events[0].change.kind, "answered");
        assert_eq!(events[0].change.ticket.as_deref(), Some(ticket.id.as_str()));
        assert!(events[0].change.id.is_empty());

        before = hub.latest_seq();
        store
            .approve_suggestion(&ticket.id, &question.id, 1)
            .expect("approve");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.kind, "approved");

        before = hub.latest_seq();
        store
            .resolve_question(&ticket.id, &question.id)
            .expect("resolve");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.kind, "resolved");

        // A pure insert stays exact: one `created` carrying the row id —
        // no id-less fingerprint echo (API parity for external adds).
        before = hub.latest_seq();
        let (late, _) = store
            .add_comment(
                &ticket.id,
                ContentTarget::Desc,
                from,
                to,
                None,
                "a late external comment",
            )
            .expect("late comment");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.kind, "created");
        assert_eq!(events[0].change.id, late.id);

        // Parity: an in-process twin (younger than the scanned world's
        // vintage) suppresses the synthetic for the same op.
        before = hub.latest_seq();
        hub.emit(Change::comment("updated", &late.id, &ticket.id));
        store
            .edit_comment(&ticket.id, &late.id, "twin-suppressed rewrite")
            .expect("edit");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(
            events.len(),
            1,
            "the synthetic twin must be suppressed by the in-process event"
        );
        assert_eq!(events[0].change.id, late.id);
    }

    /// TCK-0073 regression: a cross-process round trip completed inside
    /// one watcher window returns the row to its byte-identical baselined
    /// revision (TCK-0108: a STATUS round trip no longer does — the
    /// revision covers `status_changed_at`, so the board e2e's drag + CLI
    /// move-back tail is now a named task delta; a rename and back is the
    /// surviving case),
    /// so the ticket diff finds ZERO nameable delta even though
    /// `data_version` proved a commit. The poll tick must surface the
    /// unattributed `gap` (client remedy: refetch everything) instead of
    /// silently absorbing the write; the forced reconnect sweep stays
    /// gap-free, and the feed keeps announcing named deltas after.
    #[test]
    fn same_window_round_trip_announces_the_unattributed_gap() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let ticket = store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: "t".into(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("ticket");
        // The hub boot baselines the ticket as "t"; the revision is a
        // CONTENT hash, so renaming back to "t" reproduces it byte for
        // byte — exactly the blind spot.
        let hub = EventHub::new(dir.path()).expect("hub");

        // The in-process half: the browser's rename PATCH commits and
        // emits its own event (the emit-hook shape).
        let (_, renamed) = store
            .update_ticket(
                &ticket.id,
                &TicketPatch {
                    title: Some("t2".into()),
                    ..TicketPatch::default()
                },
            )
            .expect("rename");
        hub.emit(Change::task("updated", &renamed));

        // The external half lands in the SAME watcher window (no tick in
        // between): the CLI renames it back. The row hashes back to the
        // baseline, so the ONE poll that consumes both bumps diffs
        // against the pre-drag world and finds no nameable delta — it
        // must announce the unattributed gap, not silently absorb the
        // write.
        store
            .update_ticket(
                &ticket.id,
                &TicketPatch {
                    title: Some("t".into()),
                    ..TicketPatch::default()
                },
            )
            .expect("rename back");
        let before = hub.latest_seq();
        hub.poll_external_changes();
        let events = hub.ring_after(before);
        assert_eq!(
            events.len(),
            1,
            "the net-zero round trip must reach the clients, not vanish"
        );
        assert_eq!(events[0].change.ty, ChangeType::Gap);
        let payload: Value = serde_json::from_str(&events[0].change.payload()).expect("payload");
        assert_eq!(payload["type"], "gap");
        assert!(payload["reason"].is_string());

        // The feed stays healthy: a normal external move after the gap
        // announces exactly one task event, as always.
        let before = hub.latest_seq();
        store
            .update_ticket(
                &ticket.id,
                &TicketPatch {
                    status: Some(TicketStatus::Doing),
                    ..TicketPatch::default()
                },
            )
            .expect("move on");
        hub.poll_external_changes();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.ty, ChangeType::Task);
        assert_eq!(events[0].change.kind, "updated");

        // And the forced reconnect sweep never manufactures a gap.
        let before = hub.latest_seq();
        hub.reconcile_now();
        assert!(
            hub.ring_after(before).is_empty(),
            "a reconnect sweep stays silent"
        );
    }

    /// Hold `root`'s mirror lock on another thread (the watcher's lock is
    /// reentrant per thread, so a same-thread hold would not contend) —
    /// the stand-in for an API core or a CLI process mid-batch. Dropping
    /// the returned sender releases it; the join handle waits for that.
    fn hold_mirror_lock(root: &Path) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>) {
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let root = root.to_path_buf();
        let holder = std::thread::spawn(move || {
            let guard = crate::mirror::lock::acquire_root(&root).expect("hold the mirror lock");
            assert!(guard.is_locked());
            held_tx.send(()).expect("signal held");
            let _ = release_rx.recv();
            drop(guard);
        });
        held_rx.recv().expect("the holder holds");
        (release_tx, holder)
    }

    fn two_tickets(store: &Store) -> (String, String) {
        let mut ids = Vec::new();
        for title in ["a", "b"] {
            let ticket = store
                .create_ticket(
                    "TCK",
                    NewTicket {
                        title: title.into(),
                        status: TicketStatus::Todo,
                        theme: None,
                        release: None,
                    },
                )
                .expect("ticket");
            ids.push(ticket.id);
        }
        (ids[0].clone(), ids[1].clone())
    }

    /// The `(type, ticket)` pairs of `events`, sorted.
    fn kinds(events: &[SequencedChange]) -> Vec<(ChangeType, Option<String>)> {
        let mut out: Vec<_> = events
            .iter()
            .map(|event| (event.change.ty, event.change.ticket.clone()))
            .collect();
        out.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
        out
    }

    /// TCK-fgq3: a mirror-regenerating write is a RUN of commits (the
    /// domain row, then each regenerated file's `mirror_*` bookkeeping)
    /// under the writer's mirror lock. The watcher must never consume
    /// half of it: while the lock is held a bump stays pending, and the
    /// first free tick sees the whole batch as one delta — one `link`
    /// per endpoint, no unattributed `gap` for the bookkeeping tail.
    #[test]
    fn the_watcher_defers_while_a_mirror_batch_holds_the_lock() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let (a, b) = two_tickets(&store);
        let hub = EventHub::new(dir.path()).expect("hub");
        let before = hub.latest_seq();

        let (release, holder) = hold_mirror_lock(dir.path());
        store
            .link_add(&a, crate::store::LinkKind::Related, &b)
            .expect("link");
        hub.poll_external_changes();
        store
            .mirror_record("docs/tasks/x/ticket.md", "h", "2026-01-01T00:00:00Z", "r")
            .expect("bookkeeping tail");
        hub.poll_external_changes();
        assert!(
            hub.ring_after(before).is_empty(),
            "nothing announced mid-batch: {:?}",
            hub.ring_after(before)
        );
        // The reconnect sweep defers too.
        hub.reconcile_now();
        assert!(
            hub.ring_after(before).is_empty(),
            "the sweep skips mid-batch"
        );

        drop(release);
        holder.join().expect("holder joins");
        hub.poll_external_changes();
        let events = hub.ring_after(before);
        assert_eq!(
            kinds(&events),
            kinds_of(&[(ChangeType::Link, &a), (ChangeType::Link, &b)]),
            "one link per endpoint, no gap: {events:?}"
        );
        // Nothing left pending.
        let before = hub.latest_seq();
        hub.poll_external_changes();
        assert!(hub.ring_after(before).is_empty());
    }

    /// The control for the test above — the pre-TCK-fgq3 race, on purpose:
    /// a tick landing BETWEEN the domain commit and the bookkeeping tail
    /// (no lock held, so nothing defers it) attributes the link, and the
    /// next tick sees a delta-less bump — the unattributed gap the lock
    /// gate exists to prevent. (A finished external mirror-only write
    /// still gaps by design: TCK-0073.)
    #[test]
    fn without_the_lock_a_split_batch_gaps_on_its_tail() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let (a, b) = two_tickets(&store);
        let hub = EventHub::new(dir.path()).expect("hub");

        let before = hub.latest_seq();
        store
            .link_add(&a, crate::store::LinkKind::Related, &b)
            .expect("link");
        hub.poll_external_changes();
        assert_eq!(
            kinds(&hub.ring_after(before)),
            kinds_of(&[(ChangeType::Link, &a), (ChangeType::Link, &b)])
        );
        let before = hub.latest_seq();
        store
            .mirror_record("docs/tasks/x/ticket.md", "h", "2026-01-01T00:00:00Z", "r")
            .expect("bookkeeping tail");
        hub.poll_external_changes();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].change.ty, ChangeType::Gap);
        let payload: Value = serde_json::from_str(&events[0].change.payload()).expect("payload");
        assert_eq!(payload["reason"], UNATTRIBUTED_GAP_REASON);
    }

    /// The starvation cap: a lock held past [`WATCH_MAX_DEFER`] ticks (a
    /// long `ticket sync`, a write loop) no longer defers — the pending
    /// delta announces anyway, and the counter restarts.
    #[test]
    fn a_starved_watcher_reconciles_after_the_defer_cap() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let (a, b) = two_tickets(&store);
        let hub = EventHub::new(dir.path()).expect("hub");
        let before = hub.latest_seq();

        let (release, holder) = hold_mirror_lock(dir.path());
        store
            .link_add(&a, crate::store::LinkKind::Related, &b)
            .expect("link");
        for _ in 1..WATCH_MAX_DEFER {
            hub.poll_external_changes();
        }
        assert!(hub.ring_after(before).is_empty(), "deferred up to the cap");
        hub.poll_external_changes();
        assert_eq!(
            kinds(&hub.ring_after(before)),
            kinds_of(&[(ChangeType::Link, &a), (ChangeType::Link, &b)]),
            "the cap tick announces the delta"
        );
        // The counter restarted: the next busy bump defers again.
        let before = hub.latest_seq();
        store
            .link_remove(&a, crate::store::LinkKind::Related, &b)
            .expect("unlink");
        hub.poll_external_changes();
        assert!(
            hub.ring_after(before).is_empty(),
            "defers again after the cap"
        );
        drop(release);
        holder.join().expect("holder joins");
        hub.poll_external_changes();
        assert_eq!(
            kinds(&hub.ring_after(before)),
            kinds_of(&[(ChangeType::Link, &a), (ChangeType::Link, &b)])
        );
    }

    fn kinds_of(pairs: &[(ChangeType, &String)]) -> Vec<(ChangeType, Option<String>)> {
        let mut out: Vec<_> = pairs
            .iter()
            .map(|(ty, ticket)| (*ty, Some((*ticket).clone())))
            .collect();
        out.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
        out
    }

    /// TCK-0133: a rank-only import (a pulled or hand-edited `rank:` line)
    /// moves no revision — the watcher still announces it, as the
    /// board-order gap.
    #[test]
    fn a_rank_only_import_announces_the_board_order_gap() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let mut ids = Vec::new();
        for title in ["a", "b"] {
            let ticket = store
                .create_ticket(
                    "TCK",
                    NewTicket {
                        title: title.into(),
                        status: TicketStatus::Todo,
                        theme: None,
                        release: None,
                    },
                )
                .expect("ticket");
            ids.push(ticket.id);
        }
        let hub = EventHub::new(dir.path()).expect("hub");
        let revision = store.get_ticket(&ids[1]).unwrap().unwrap().revision;
        assert!(store
            .set_card_rank_imported(&ids[1], Some(&crate::store::rank::key(1)))
            .expect("import rank"));
        assert_eq!(
            store.get_ticket(&ids[1]).unwrap().unwrap().revision,
            revision
        );
        let before = hub.latest_seq();
        hub.poll_external_changes();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.ty, ChangeType::Gap);
        let payload: Value = serde_json::from_str(&events[0].change.payload()).expect("payload");
        assert_eq!(payload["reason"], BOARD_ORDER_GAP_REASON);
    }

    /// The insert-sweep/baseline invariant (TCK-0025's Run 2 finding):
    /// the rows a sweep announces are seeded into the fingerprint
    /// baseline in the SAME pass, so (a) the FIRST mutation after an
    /// insert batch from empty announces exactly one event with the op's
    /// kind — the old reconcile scanned fingerprints with the OLD
    /// watermark in the pass that advanced it, so the ticket's first
    /// post-batch scan only recorded the baseline and swallowed the
    /// delta; (b) a pure insert still yields exactly one `created` — a
    /// forced re-scan (an unrelated `data_version` bump) echoes nothing,
    /// both for a ticket booted from empty and for one with older rows
    /// (the old code echoed a phantom `updated` there); (c) the
    /// in-process `created` twin keeps suppressing the sweep's synthetic
    /// (API parity).
    #[test]
    fn insert_batch_seeds_baselines_for_the_next_flip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let ticket = store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: "t".into(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("ticket");
        store
            .set_ticket_content(&ticket.id, ContentTarget::Desc, "hello line\n")
            .expect("desc");
        // The hub boots BEFORE any comment/question exists: the ticket
        // enters the world with no fingerprint baseline.
        let hub = EventHub::new(dir.path()).expect("hub");
        let from = Anchor::parse("L1-C1").expect("from");
        let to = Anchor::parse("L1-C5").expect("to");

        // (a)+(b) The insert batch from empty (the store is another
        // connection — the external write source).
        let mut first_comment = String::new();
        for text in ["first note", "second note"] {
            let (comment, _) = store
                .add_comment(&ticket.id, ContentTarget::Desc, from, to, None, text)
                .expect("comment");
            if first_comment.is_empty() {
                first_comment = comment.id;
            }
        }
        let questions = store
            .add_questions(
                &ticket.id,
                &[NewQuestion {
                    body: crate::discussion::QuestionBody::plain(
                        "ship it?".into(),
                        vec!["yes".into()],
                    ),
                }],
            )
            .expect("questions");
        store
            .add_questions(
                &ticket.id,
                &[NewQuestion {
                    body: crate::discussion::QuestionBody::plain(
                        "really?".into(),
                        vec!["yes".into()],
                    ),
                }],
            )
            .expect("questions");
        let mut before = hub.latest_seq();
        hub.reconcile_now();
        let events = hub.ring_after(before);
        let announced: Vec<(&str, &str)> = events
            .iter()
            .map(|event| (event.change.ty.as_str(), event.change.kind))
            .collect();
        assert_eq!(
            announced,
            vec![
                ("comment", "created"),
                ("comment", "created"),
                ("question", "created"),
                ("question", "created"),
            ],
            "the batch announces exactly the four inserts"
        );
        assert_eq!(events[0].change.id, first_comment);
        assert_eq!(events[2].change.id, questions[0].question.id);

        // (b) A forced re-scan with no further writes: silence.
        before = hub.latest_seq();
        hub.reconcile_now();
        assert_eq!(
            hub.ring_after(before).len(),
            0,
            "a pure insert may not echo on a later scan"
        );

        // (a) THE FIRST FLIP after the batch (no scan in between — the
        // swallowed window): exactly one `closed` synthetic.
        before = hub.latest_seq();
        store
            .set_comment_status(&ticket.id, &first_comment, false)
            .expect("close");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1, "the first comment flip must announce");
        assert_eq!(events[0].change.ty, ChangeType::Comment);
        assert_eq!(events[0].change.kind, "closed");
        assert_eq!(events[0].change.ticket.as_deref(), Some(ticket.id.as_str()));
        assert!(events[0].change.id.is_empty());

        // The question twin of the same window: `answer` announces.
        before = hub.latest_seq();
        store
            .answer_question(&ticket.id, &questions[0].question.id, "yes, after review")
            .expect("answer");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1, "the first question flip must announce");
        assert_eq!(events[0].change.ty, ChangeType::Question);
        assert_eq!(events[0].change.kind, "answered");
        assert_eq!(events[0].change.ticket.as_deref(), Some(ticket.id.as_str()));

        // Later flips keep announcing (the old failure's tail behavior).
        before = hub.latest_seq();
        store
            .resolve_question(&ticket.id, &questions[0].question.id)
            .expect("resolve");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.kind, "resolved");

        // (b) A pure insert on the now-baselined ticket: one `created`,
        // and the forced re-scan after it stays silent (the old code
        // emitted a phantom `updated` — the baseline lag echo).
        before = hub.latest_seq();
        let (late, _) = store
            .add_comment(
                &ticket.id,
                ContentTarget::Desc,
                from,
                to,
                None,
                "a late external comment",
            )
            .expect("late comment");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.kind, "created");
        assert_eq!(events[0].change.id, late.id);
        before = hub.latest_seq();
        hub.reconcile_now();
        assert_eq!(
            hub.ring_after(before).len(),
            0,
            "no phantom fingerprint echo after a pure insert"
        );

        // (c) API parity: an in-process `created` twin (the store write
        // commits, then the core emits) suppresses the sweep's synthetic
        // for the same row; the seeding keeps the next diff clean.
        before = hub.latest_seq();
        let (twin, _) = store
            .add_comment(
                &ticket.id,
                ContentTarget::Desc,
                from,
                to,
                None,
                "an in-process comment",
            )
            .expect("twin comment");
        hub.emit(Change::comment("created", &twin.id, &ticket.id));
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1, "the twin is the only event");
        assert_eq!(events[0].change.id, twin.id);
        assert_eq!(events[0].change.kind, "created");
    }

    /// TCK-0027's Run 2 finding 1 (the multi-delta window): several
    /// mutations of one ticket inside ONE reconcile window must announce
    /// EVERY op's kind — the diff per dimension (answer+resolve,
    /// approve+resolve), the seed path (a just-inserted row mutated
    /// before the announcing scan: `created` AND the flip(s)), pure
    /// inserts still exactly one `created` each (API parity), and
    /// in-process twins still suppressing the synthetics of a
    /// multi-op window. The old ranked-single-kind diff consumed the
    /// loser into the baseline forever (no self-heal: the feed stays
    /// "connected").
    #[test]
    fn multi_delta_windows_announce_every_op() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let ticket = store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: "t".into(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("ticket");
        store
            .set_ticket_content(&ticket.id, ContentTarget::Desc, "hello line\n")
            .expect("desc");
        let seeded = store
            .add_questions(
                &ticket.id,
                &[NewQuestion {
                    body: crate::discussion::QuestionBody::plain(
                        "baselined?".into(),
                        vec!["yes".into(), "no".into()],
                    ),
                }],
            )
            .expect("questions");
        let baselined = seeded[0].question.id.clone();
        // The hub boots AFTER the seed: the row is inside the baseline
        // (the fingerprint-diff path), later inserts ride the seed path.
        let hub = EventHub::new(dir.path()).expect("hub");

        // (diff path) answer + resolve of the BASELINED question inside
        // one window: both kinds, neither consumed.
        let mut before = hub.latest_seq();
        store
            .answer_question(&ticket.id, &baselined, "yes, immediately")
            .expect("answer");
        store
            .resolve_question(&ticket.id, &baselined)
            .expect("resolve");
        hub.reconcile_now();
        let announced: Vec<(&str, &str)> = hub
            .ring_after(before)
            .iter()
            .map(|event| (event.change.ty.as_str(), event.change.kind))
            .collect();
        assert_eq!(
            announced,
            vec![("question", "resolved"), ("question", "answered")],
            "answer+resolve in one window announces BOTH kinds"
        );

        // (diff path) approve + resolve of a second BASELINED question.
        let second = store
            .add_questions(
                &ticket.id,
                &[NewQuestion {
                    body: crate::discussion::QuestionBody::plain(
                        "fresh base?".into(),
                        vec!["yes".into()],
                    ),
                }],
            )
            .expect("questions");
        let second = second[0].question.id.clone();
        hub.reconcile_now(); // sweep the insert into the baseline
        before = hub.latest_seq();
        store
            .approve_suggestion(&ticket.id, &second, 1)
            .expect("approve");
        store
            .resolve_question(&ticket.id, &second)
            .expect("resolve");
        hub.reconcile_now();
        let announced: Vec<(&str, &str)> = hub
            .ring_after(before)
            .iter()
            .map(|event| (event.change.ty.as_str(), event.change.kind))
            .collect();
        assert_eq!(
            announced,
            vec![("question", "approved"), ("question", "resolved")],
            "approve+resolve in one window announces both, no phantom answered"
        );

        // (seed path) insert + answer before ANY scan: the exact-id
        // `created` AND the flip (the old absorb consumed the flip).
        before = hub.latest_seq();
        let batch = store
            .add_questions(
                &ticket.id,
                &[NewQuestion {
                    body: crate::discussion::QuestionBody::plain("rushed?".into(), vec![]),
                }],
            )
            .expect("questions");
        store
            .answer_question(&ticket.id, &batch[0].question.id, "rushed answer")
            .expect("answer");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        let announced: Vec<(&str, &str, bool)> = events
            .iter()
            .map(|event| {
                (
                    event.change.ty.as_str(),
                    event.change.kind,
                    event.change.id.is_empty(),
                )
            })
            .collect();
        assert_eq!(
            announced,
            vec![
                ("question", "created", false),
                ("question", "answered", true)
            ],
            "insert+answer pre-scan announces the created AND the flip"
        );

        // (seed path) the full lifecycle pre-scan: created + approved +
        // resolved, every mutation exactly once, none consumed.
        before = hub.latest_seq();
        let batch = store
            .add_questions(
                &ticket.id,
                &[NewQuestion {
                    body: crate::discussion::QuestionBody::plain(
                        "whole loop?".into(),
                        vec!["yes".into()],
                    ),
                }],
            )
            .expect("questions");
        store
            .approve_suggestion(&ticket.id, &batch[0].question.id, 1)
            .expect("approve");
        store
            .resolve_question(&ticket.id, &batch[0].question.id)
            .expect("resolve");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        let announced: Vec<(&str, &str)> = events
            .iter()
            .map(|event| (event.change.ty.as_str(), event.change.kind))
            .collect();
        assert_eq!(
            announced,
            vec![
                ("question", "created"),
                ("question", "approved"),
                ("question", "resolved"),
            ],
            "the whole loop in one window announces all three"
        );

        // (parity) a PURE insert still announces exactly one `created` —
        // the seed's zero dimensions add nothing (API parity).
        before = hub.latest_seq();
        let pure = store
            .add_questions(
                &ticket.id,
                &[NewQuestion {
                    body: crate::discussion::QuestionBody::plain(
                        "plain open?".into(),
                        vec!["maybe".into()],
                    ),
                }],
            )
            .expect("questions");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1, "a pure insert is exactly one event");
        assert_eq!(events[0].change.kind, "created");
        assert_eq!(events[0].change.id, pure[0].question.id);

        // (parity) in-process twins of a multi-op window: the ring's
        // exact events are the whole announcement — the seed's flips for
        // the same ops are suppressed (one emit per op, none doubled).
        before = hub.latest_seq();
        let twin = store
            .add_questions(
                &ticket.id,
                &[NewQuestion {
                    body: crate::discussion::QuestionBody::plain(
                        "in-process?".into(),
                        vec!["yes".into()],
                    ),
                }],
            )
            .expect("questions");
        let twin_id = twin[0].question.id.clone();
        hub.emit(Change::question("created", &twin_id, &ticket.id));
        store
            .approve_suggestion(&ticket.id, &twin_id, 1)
            .expect("approve");
        hub.emit(Change::question("approved", &twin_id, &ticket.id));
        store
            .resolve_question(&ticket.id, &twin_id)
            .expect("resolve");
        hub.emit(Change::question("resolved", &twin_id, &ticket.id));
        hub.reconcile_now();
        let events = hub.ring_after(before);
        let announced: Vec<(&str, &str)> = events
            .iter()
            .map(|event| (event.change.kind, event.change.id.as_str()))
            .collect();
        assert_eq!(
            announced,
            vec![
                ("created", twin_id.as_str()),
                ("approved", twin_id.as_str()),
                ("resolved", twin_id.as_str()),
            ],
            "the in-process twins are the only events for the window"
        );

        // (consecutive windows, same kind) resolve q-A in one window,
        // resolve q-B in the NEXT: both announce — the ring twin floor
        // must not let scan N's own `resolved` emission swallow scan
        // N+1's genuinely-new `resolved` (the phase-1 snapshot predates
        // the phase-2 emissions; see HubInner::synthetic_seq).
        let pair = store
            .add_questions(
                &ticket.id,
                &[
                    NewQuestion {
                        body: crate::discussion::QuestionBody::plain("pair one?".into(), vec![]),
                    },
                    NewQuestion {
                        body: crate::discussion::QuestionBody::plain("pair two?".into(), vec![]),
                    },
                ],
            )
            .expect("questions");
        for id in [&pair[0].question.id, &pair[1].question.id] {
            store
                .answer_question(&ticket.id, id, "yes")
                .expect("answer");
        }
        hub.reconcile_now(); // baseline both (answers announced, consumed)
        before = hub.latest_seq();
        store
            .resolve_question(&ticket.id, &pair[0].question.id)
            .expect("resolve one");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].change.kind, "resolved");
        before = hub.latest_seq();
        store
            .resolve_question(&ticket.id, &pair[1].question.id)
            .expect("resolve two");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        assert_eq!(
            events.len(),
            1,
            "the SECOND consecutive resolve must not be swallowed by the first's ring twin"
        );
        assert_eq!(events[0].change.kind, "resolved");

        // (comments twin) remove + close of two rows in one window: both
        // kinds; and a just-inserted comment closed pre-scan: `created` +
        // `closed` (the comment seed's knowable dimensions).
        let from = Anchor::parse("L1-C1").expect("from");
        let to = Anchor::parse("L1-C5").expect("to");
        let (one, _) = store
            .add_comment(&ticket.id, ContentTarget::Desc, from, to, None, "one")
            .expect("comment one");
        let (two, _) = store
            .add_comment(&ticket.id, ContentTarget::Desc, from, to, None, "two")
            .expect("comment two");
        hub.reconcile_now(); // sweep + baseline both rows
        before = hub.latest_seq();
        store
            .remove_comment(&ticket.id, &one.id)
            .expect("remove one");
        store
            .set_comment_status(&ticket.id, &two.id, false)
            .expect("close two");
        hub.reconcile_now();
        let announced: Vec<(&str, &str)> = hub
            .ring_after(before)
            .iter()
            .map(|event| (event.change.ty.as_str(), event.change.kind))
            .collect();
        assert_eq!(
            announced,
            vec![("comment", "deleted"), ("comment", "closed")],
            "remove+close in one window announces both kinds"
        );

        before = hub.latest_seq();
        let (seeded_flip, _) = store
            .add_comment(
                &ticket.id,
                ContentTarget::Desc,
                from,
                to,
                None,
                "born then closed",
            )
            .expect("comment");
        store
            .set_comment_status(&ticket.id, &seeded_flip.id, false)
            .expect("close pre-scan");
        hub.reconcile_now();
        let events = hub.ring_after(before);
        let announced: Vec<(&str, &str)> = events
            .iter()
            .map(|event| (event.change.kind, event.change.id.as_str()))
            .collect();
        assert_eq!(
            announced,
            vec![("created", seeded_flip.id.as_str()), ("closed", "")],
            "insert+close pre-scan announces the created AND the flip"
        );
    }

    #[test]
    fn reconnect_replay_raises_the_dedupe_floor() {
        let replay = vec![
            SequencedChange {
                seq: 5,
                change: Change::theme("created", "a"),
            },
            SequencedChange {
                seq: 6,
                change: Change::theme("deleted", "a"),
            },
        ];
        let mut last_sent = reconnect_floor(4, &replay);
        assert_eq!(last_sent, 6, "the floor covers the replayed seqs");
        assert!(matches!(
            live_frame(Ok(replay[1].clone()), &mut last_sent),
            LiveFrame::Skip
        ));
        let fresh = SequencedChange {
            seq: 7,
            change: Change::theme("created", "b"),
        };
        assert!(matches!(
            live_frame(Ok(fresh), &mut last_sent),
            LiveFrame::Frame(_)
        ));
        assert_eq!(last_sent, 7);
        // Nothing to replay: the floor stays at the resume id.
        assert_eq!(reconnect_floor(4, &[]), 4);
    }

    /// Malformed Last-Event-ID values are ignored (reconnect robustness).
    #[test]
    fn malformed_last_event_id_is_ignored() {
        let mut headers = HeaderMap::new();
        headers.insert("last-event-id", "12".parse().expect("header value"));
        assert_eq!(last_event_id(&headers), Some(12));
        headers.insert("last-event-id", "junk".parse().expect("header value"));
        assert_eq!(last_event_id(&headers), None);
    }

    /// The live loop's recv mapping: new seqs frame, replayed twins skip,
    /// lag becomes the gap nudge, a closed channel ends the event stream.
    #[test]
    fn live_frame_maps_recv_results() {
        let event = SequencedChange {
            seq: 7,
            change: Change::theme("created", "x"),
        };
        let mut last_sent = 6u64;
        match live_frame(Ok(event.clone()), &mut last_sent) {
            LiveFrame::Frame(_) => {}
            other => panic!("expected a frame, got {other:?}"),
        }
        assert_eq!(last_sent, 7);
        // The replayed twin: already at or below the floor.
        assert!(matches!(
            live_frame(Ok(event), &mut last_sent),
            LiveFrame::Skip
        ));
        // A slow client lags: the gap nudge, and the floor keeps its
        // last REAL event (the reconnect replay point stays honest).
        let before = last_sent;
        assert!(matches!(
            live_frame(Err(broadcast::error::RecvError::Lagged(9)), &mut last_sent),
            LiveFrame::Frame(_)
        ));
        assert_eq!(last_sent, before);
        assert!(matches!(
            live_frame(Err(broadcast::error::RecvError::Closed), &mut last_sent),
            LiveFrame::End
        ));
    }
}
