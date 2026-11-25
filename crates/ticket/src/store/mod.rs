//! SQLite storage layer: connection management, schema migrations, and the
//! typed query surface (SPEC §5.1/§10, TCK-0002). All product SQL lives
//! inside `src/store/` (CONVENTIONS) — no other module touches rusqlite.
//!
//! Concurrency model (SPEC §10): WAL journaling plus a 5s busy timeout lets
//! CLI processes and (later) the server coexist on one database, and every
//! ID allocation runs inside `BEGIN IMMEDIATE` so counters are race-free
//! across threads and processes. One connection per process; the server may
//! add a pool later, serializing writes through a mutex.

mod activity;
mod aliases;
mod assets;
mod changes;
#[cfg(debug_assertions)]
mod dev_guard;
mod discussion;
mod fts;
mod keys;
mod leases;
mod links;
mod lookup;
mod mirror_lines;
mod mirror_state;
mod parents;
mod query;
pub mod rank;
mod reader;
mod schema;
mod seeds;
mod status_notes;
mod streams;
#[doc(hidden)]
pub mod testing;
mod themes;
mod tickets;

mod comments;
mod questions;
mod readiness;

// TCK-0029: the embedding index tables + typed surface. Feature-gated —
// default builds contain none of this (and never create the tables; see
// the module docs for the lazy-DDL deviation from the migration rule).
#[cfg(feature = "embeddings")]
mod embeddings;

use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, ErrorCode, Row};

use crate::consts::{TICKET_DB_FILE, TICKET_DIR_NAME};
use crate::error::{ErrorKind, TicketError};
use crate::model::{Counter, Theme, Ticket};

pub use activity::{ActivityTicket, EventLog, LoggedEvent};
pub use aliases::{IdMatches, ReadId, TicketRef, MAX_ID_MATCHES};
pub use assets::{AssetRename, AssetReplay, MimeOf, NewAsset, NewBytes};
pub use changes::{ChangeMark, EventNow, TicketNow};
pub use comments::CommentFilter;
pub use discussion::ReplayReport;
#[cfg(feature = "embeddings")]
pub use embeddings::{
    decode_vec, encode_vec, EmbedStateRow, EmbeddingCounts, EmbeddingRow, NewEmbeddingChunk,
    NewTicketEmbedding,
};
pub use fts::{
    chunk_body, FtsConsistency, FtsHit, FtsRow, SOURCE_ASSET, SOURCE_COMMENT, SOURCE_DESC,
    SOURCE_QUESTION, SOURCE_REPORT, SOURCE_SPEC, SOURCE_TITLE,
};
pub(crate) use keys::validate_key;
pub use leases::ExpiredLease;
pub use links::{invalid_link_kind, LinkChange, LinkEntries, LinkEntry, LinkKind, LinkedReport};
pub use lookup::IdHit;
pub use mirror_lines::GeneratedLines;
pub use mirror_state::{GenerationRecord, PriorGeneration};
pub use parents::{is_open_status, suggested_status, ChildEntry, ParentFamily, OPEN_LANE_ORDER};
pub use query::QueryTicket;
pub use questions::{
    EditedQuestion, InboxCounts, NewAssetFile, NewQuestion, ProjectQuestion, QuestionFilter,
    QuestionView,
};
pub use reader::{ChangeProbe, FileId};
pub use readiness::{NotReady, NotReadyReasons, ReasonLabels};
pub(crate) use seeds::DEFAULT_THEMES;
pub use streams::{DroppedClaim, StreamRow, StreamSpec};
pub use themes::{
    derive_theme_slug, validate_new_theme, validate_theme_patch, NewTheme, ThemePatch, ThemeUsage,
    ValidTheme,
};
pub(crate) use themes::{validate_color, validate_explicit_slug, validate_theme_name};
pub(crate) use tickets::{deleted_mutation_error, validate_title};
pub use tickets::{
    format_ticket_id, invalid_status, is_lost_claim, reason_without_status, stale_revision_error,
    AdoptTicket, BoardPosition, ClaimMode, ClaimRequest, ContentTarget, ContentWrite,
    DeletedFilter, ListedTicket, NewDocuments, NewTicket, PurgeReport, TicketCounts, TicketFilter,
    TicketLinks, TicketOrder, TicketPatch,
};

/// How many times [`enable_wal`] retries the WAL switch while another
/// process holds the database, and how long it waits between attempts
/// (bounded worst case: 10 × 50 ms).
const WAL_SWITCH_ATTEMPTS: u32 = 10;
const WAL_SWITCH_BACKOFF: Duration = Duration::from_millis(50);

/// The ID-allocation counters held in the `counters` table (SPEC §4.1:
/// per-project, monotonic from 1, zero-padded only at render time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterKind {
    /// Ticket numbers: `TCK-0042` ← counter 42.
    Ticket,
    /// Comment numbers: `c-000123` ← counter 123.
    Comment,
    /// Question numbers: `q-000045` ← counter 45.
    Question,
    /// Asset numbers (`a-000012`, TCK-0086) — no longer drawn from since
    /// TCK-5yyv (hash ids); the row stays. Deliberately NOT in [`CounterKind::ALL`]: that array is what the SHIPPED v1 seed hook
    /// iterates, and shipped migration hooks never change (append-only
    /// rules) — the asset counter seeds in the v6 step instead, and every
    /// write path ensure-seeds before allocating (the comment pattern).
    Asset,
}

impl CounterKind {
    /// The v1 seed set — frozen: `seed_v1` is a shipped migration hook, so
    /// this array's membership and order are part of schema history. Later
    /// counters (`asset`, TCK-0086) seed in their own migration step.
    pub const ALL: [CounterKind; 3] = [
        CounterKind::Ticket,
        CounterKind::Comment,
        CounterKind::Question,
    ];

    /// The `counters.name` value for this kind.
    pub fn as_str(self) -> &'static str {
        match self {
            CounterKind::Ticket => "ticket",
            CounterKind::Comment => "comment",
            CounterKind::Question => "question",
            CounterKind::Asset => "asset",
        }
    }
}

/// Peek at the ticket-row count (live and soft-deleted) of the database
/// under `project_root` WITHOUT adopting it (TCK-0104: a git worktree's
/// own database that the worktree redirect bypasses): a read-only
/// connection — no directory creation, no WAL switch, no migrations.
/// Best-effort: `None` when the file is absent, unopenable, or not a
/// ticket database (the caller only uses this for an advisory note).
pub fn peek_ticket_rows(project_root: &Path) -> Option<i64> {
    let db_path = project_root.join(TICKET_DIR_NAME).join(TICKET_DB_FILE);
    if !db_path.is_file() {
        return None;
    }
    let conn = Connection::open_with_flags(
        &db_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    conn.query_row("SELECT COUNT(*) FROM tickets", (), |row| row.get(0))
        .ok()
}

/// A long-lived handle to `<project>/.ticket/ticket.db` (one connection per
/// process, SPEC §10). Opening creates the `.ticket/` directory and applies
/// pending migrations.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
    /// TCK-0128 test determinism: `Some(state)` swaps the `randomblob`
    /// id draw for a seeded splitmix64 stream ([`Store::with_id_seed`]).
    id_seed: std::cell::Cell<Option<u64>>,
    /// TCK-0131: the comment/question ids' own seeded stream (derived from
    /// the same seed), so a seeded test's ticket ids do not depend on how
    /// many comments it drew in between.
    discussion_seed: std::cell::Cell<Option<u64>>,
    /// TCK-5yyv: the asset ids' own seeded stream, so it never shifts the
    /// other two.
    asset_seed: std::cell::Cell<Option<u64>>,
    /// TCK-0137: the actor local writes record (status-history entries,
    /// discussion events' `by`) — set by the command cores through
    /// [`crate::project::resolution::ResolvedProject::stamp_actor`];
    /// `None` = unknown. Import and replay paths never read it (their
    /// actors come from the files).
    actor: std::cell::RefCell<Option<String>>,
    /// TCK-5cra: the mutation pre-flight's `mirror_meta` bookkeeping,
    /// queued ([`Store::mirror_meta_defer`]) instead of written. It lands
    /// inside the next committing write transaction ([`Store::finish_tx`])
    /// — so a command that fails before writing leaves no trace; a
    /// rolled-back transaction keeps it. Reads see it
    /// ([`Store::mirror_meta_get`]): the pre-flight's own decisions (the
    /// pause the imports honour) hold within the command. Scoped to one
    /// command: a long-lived handle (the server's) discards it around
    /// every request and watcher tick.
    pending_meta: std::cell::RefCell<Vec<(String, Option<String>)>>,
}

impl Store {
    /// Open (creating if needed) `<project_root>/.ticket/ticket.db` and
    /// apply pending migrations. PRAGMAs set on every open: WAL journal
    /// mode, `foreign_keys=ON`, and a 5s busy timeout (SPEC §10).
    pub fn open(project_root: impl AsRef<Path>) -> Result<Store, TicketError> {
        let root = project_root.as_ref();
        #[cfg(debug_assertions)]
        dev_guard::check(root)?;
        let mut conn = connect(root)?;
        schema::migrate(&mut conn)?;
        Ok(Store::over(conn))
    }

    /// A handle over an open, migrated connection.
    fn over(conn: Connection) -> Store {
        Store {
            conn,
            id_seed: std::cell::Cell::new(None),
            discussion_seed: std::cell::Cell::new(None),
            asset_seed: std::cell::Cell::new(None),
            actor: std::cell::RefCell::new(None),
            pending_meta: std::cell::RefCell::new(Vec::new()),
        }
    }

    /// Deterministic ticket ids for tests (TCK-0128): every later
    /// allocation on THIS handle draws from a splitmix64 stream seeded with
    /// `seed` instead of SQLite's `randomblob(8)`. There is deliberately no
    /// environment hook — production ids are always random.
    #[doc(hidden)]
    pub fn with_id_seed(self, seed: u64) -> Store {
        self.set_id_seed(seed);
        self
    }

    /// [`Store::with_id_seed`] on a borrowed handle.
    #[doc(hidden)]
    pub fn set_id_seed(&self, seed: u64) {
        self.id_seed.set(Some(seed));
        self.discussion_seed.set(Some(seed ^ 0xD15C_0551_0000_0131));
        self.asset_seed.set(Some(seed ^ 0xA55E_7109_0000_0022));
    }

    /// [`Store::draw_id_bits`] for comment/question ids (TCK-0131): the
    /// same `randomblob(8)`, or the seeded discussion stream.
    pub(crate) fn draw_discussion_bits(&self) -> Result<u64, TicketError> {
        if let Some(state) = self.discussion_seed.get() {
            let next = crate::ids::splitmix64(state);
            self.discussion_seed.set(Some(next));
            return Ok(next);
        }
        self.draw_id_bits()
    }

    /// [`Store::draw_id_bits`] for asset ids (TCK-5yyv): the same
    /// `randomblob(8)`, or the seeded asset stream.
    pub(crate) fn draw_asset_bits(&self) -> Result<u64, TicketError> {
        if let Some(state) = self.asset_seed.get() {
            let next = crate::ids::splitmix64(state);
            self.asset_seed.set(Some(next));
            return Ok(next);
        }
        self.draw_id_bits()
    }

    /// 64 random bits for one id draw: `SELECT randomblob(8)` (no new
    /// dependency, SQL stays in the store), or the next value of the
    /// seeded stream.
    pub(crate) fn draw_id_bits(&self) -> Result<u64, TicketError> {
        if let Some(state) = self.id_seed.get() {
            let next = crate::ids::splitmix64(state);
            self.id_seed.set(Some(next));
            return Ok(next);
        }
        let blob: Vec<u8> = self
            .conn
            .query_row("SELECT randomblob(8)", (), |row| row.get(0))?;
        let mut bytes = [0u8; 8];
        for (slot, byte) in bytes.iter_mut().zip(blob) {
            *slot = byte;
        }
        Ok(u64::from_be_bytes(bytes))
    }

    /// Set the actor later local writes record (TCK-0137).
    pub fn set_actor(&self, actor: Option<String>) {
        *self.actor.borrow_mut() = actor;
    }

    /// The actor local writes record (TCK-0137; `None` = unknown).
    pub fn actor(&self) -> Option<String> {
        self.actor.borrow().clone()
    }

    /// The current database schema level (`PRAGMA user_version`); equals
    /// [`crate::consts::STORAGE_SCHEMA_VERSION`] after a successful open.
    pub fn schema_version(&self) -> Result<u32, TicketError> {
        schema::user_version(&self.conn)
    }

    /// Raw access to the underlying connection. Product code goes through
    /// typed methods (all SQL stays in `src/store/`); this escape hatch
    /// exists for the storage-layer's own tests and later store-internal
    /// modules.
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// `true` when no transaction is open on this connection (TCK-0136):
    /// the mirror lock asserts it at acquire — the lock is always taken
    /// before any SQLite write transaction, never inside one.
    pub fn is_autocommit(&self) -> bool {
        self.conn.is_autocommit()
    }

    /// Allocate the next number for `kind` (SPEC §4.1: counters are
    /// per-project, monotonic from 1, never reused). The read-increment
    /// pair runs inside `BEGIN IMMEDIATE`, so allocations from concurrent
    /// threads/processes serialize through SQLite and can never duplicate
    /// or interleave (SPEC §10). This is the primitive TCK-0004 builds
    /// `TCK-0001`-style IDs on; shortcode prefixing and zero-padding are
    /// render-time concerns, not storage ones.
    pub fn next_id(&self, kind: CounterKind) -> Result<i64, TicketError> {
        self.conn.execute("BEGIN IMMEDIATE", ())?;
        match self.allocate(kind) {
            Ok(allocated) => {
                self.conn.execute("COMMIT", ())?;
                Ok(allocated)
            }
            Err(err) => {
                // Best-effort rollback so the connection is reusable; the
                // allocation error is the meaningful one to report.
                let _ = self.conn.execute("ROLLBACK", ());
                Err(err)
            }
        }
    }

    /// Read-increment one counter, inside the caller's `BEGIN IMMEDIATE`
    /// transaction. Returns the newly allocated number (old value + 1).
    fn allocate(&self, kind: CounterKind) -> Result<i64, TicketError> {
        let name = kind.as_str();
        let current: i64 = match self.conn.query_row(
            "SELECT value FROM counters WHERE name = ?1",
            [name],
            |row| row.get(0),
        ) {
            Ok(value) => value,
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                return Err(TicketError::new(
                    ErrorKind::NotFound,
                    format!(
                        "counter '{name}' is not seeded — the database was likely created or \
                         modified by an incompatible version of ticket"
                    ),
                ));
            }
            Err(err) => return Err(err.into()),
        };
        let allocated = current + 1;
        let changed = self.conn.execute(
            "UPDATE counters SET value = ?1 WHERE name = ?2",
            params![allocated, name],
        )?;
        if changed != 1 {
            return Err(TicketError::new(
                ErrorKind::Storage,
                format!("counter row '{name}' vanished mid-transaction"),
            ));
        }
        Ok(allocated)
    }

    /// Fetch one ticket row, mapped to [`Ticket`]. `Ok(None)` when the id
    /// does not exist. (Full CRUD lands in TCK-0004.)
    pub fn get_ticket(&self, id: &str) -> Result<Option<Ticket>, TicketError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, num, title, status, theme, release, created_at, modified_at, \
             closed_at, status_changed_at, status_history, assignee, claimed_at, lease_ttl, lease_expires_at, desc_hash, spec_hash, report_hash, revision, description, spec, report, \
             deleted_at, card_rank, \
             (SELECT old_id FROM ticket_aliases WHERE ticket_aliases.new_id = tickets.id) AS was \
             FROM tickets WHERE id = ?1",
        )?;
        let mut rows = stmt.query([id])?;
        match rows.next()? {
            Some(row) => Ok(Some(map_ticket(row)?)),
            None => Ok(None),
        }
    }

    /// Fetch one theme by slug, mapped to [`Theme`]. `Ok(None)` when the
    /// slug does not exist. (The registry CRUD itself lives in
    /// [`Store::theme_add`] and friends — TCK-0008.)
    pub fn get_theme(&self, slug: &str) -> Result<Option<Theme>, TicketError> {
        let mut stmt = self
            .conn
            .prepare("SELECT slug, name, description, color FROM themes WHERE slug = ?1")?;
        let mut rows = stmt.query([slug])?;
        match rows.next()? {
            Some(row) => Ok(Some(Theme {
                slug: row.get("slug")?,
                name: row.get("name")?,
                description: row.get("description")?,
                color: row.get("color")?,
            })),
            None => Ok(None),
        }
    }

    /// Count live (non-deleted) tickets. Used by `project list`/`show`
    /// (TCK-0003); stays 0 until ticket CRUD lands (TCK-0004).
    pub fn ticket_count(&self) -> Result<i64, TicketError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM tickets WHERE deleted_at IS NULL",
            (),
            |row| row.get(0),
        )?;
        Ok(count)
    }

    /// Count live tickets that are not closed: what the web UI shows for a
    /// project (TCK-590a).
    pub fn open_ticket_count(&self) -> Result<i64, TicketError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM tickets \
             WHERE deleted_at IS NULL AND status NOT IN ('done','canceled')",
            (),
            |row| row.get(0),
        )?;
        Ok(count)
    }

    /// Count themes in the registry (used by `project show`).
    pub fn theme_count(&self) -> Result<i64, TicketError> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM themes", (), |row| row.get(0))?;
        Ok(count)
    }

    /// All counter rows, ordered by name (used to verify seeds; ID
    /// allocation goes through [`Store::next_id`]).
    pub fn list_counters(&self) -> Result<Vec<Counter>, TicketError> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, value FROM counters ORDER BY name")?;
        let counters = stmt
            .query_map((), |row| {
                Ok(Counter {
                    name: row.get("name")?,
                    value: row.get("value")?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(counters)
    }
}

/// Open (creating if needed) `<root>/.ticket/ticket.db` with the PRAGMAs
/// every connection carries (SPEC §10): a 5s busy timeout, WAL journal mode
/// and `foreign_keys=ON`. No migration — [`Store::open`] and
/// [`testing::create_at_version`] each run their own.
fn connect(root: &Path) -> Result<Connection, TicketError> {
    let ticket_dir = root.join(TICKET_DIR_NAME);
    std::fs::create_dir_all(&ticket_dir).map_err(|err| {
        TicketError::new(
            ErrorKind::Storage,
            format!(
                "cannot create ticket directory {}: {err} — check that the parent path \
                 exists and is writable",
                ticket_dir.display()
            ),
        )
    })?;
    let db_path = ticket_dir.join(TICKET_DB_FILE);
    let conn = Connection::open(&db_path).map_err(|err| {
        TicketError::new(
            ErrorKind::Storage,
            format!(
                "cannot open database {}: {err} — the file may be corrupt, unreadable, \
                 or locked by another process",
                db_path.display()
            ),
        )
    })?;

    // The busy timeout must be armed before WAL is set: the mode switch
    // itself may have to wait on competing connections.
    conn.busy_timeout(Duration::from_millis(5000))?;
    enable_wal(&conn, &db_path)?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    let fk_on: i64 = conn.query_row("PRAGMA foreign_keys", (), |row| row.get(0))?;
    if fk_on != 1 {
        return Err(TicketError::new(
            ErrorKind::Storage,
            format!(
                "failed to enable foreign key enforcement on {}",
                db_path.display()
            ),
        ));
    }
    Ok(conn)
}

/// Switch the database to WAL journal mode, retrying briefly on
/// `SQLITE_BUSY`: the mode change takes an exclusive lock and — documented
/// SQLite behavior — **does not invoke the busy handler** when changing
/// into WAL mode, so two processes racing the first open of a fresh
/// database used to fail here (TCK-0002 verifier Run 2 finding 1). The
/// winner's conversion finishes in milliseconds; the loser's next attempt
/// sees `wal` and proceeds. Complements the in-transaction migration
/// re-check in [`schema::migrate`].
fn enable_wal(conn: &Connection, db_path: &Path) -> Result<(), TicketError> {
    let mut last_busy: Option<rusqlite::ffi::Error> = None;
    for _ in 0..WAL_SWITCH_ATTEMPTS {
        match conn.query_row("PRAGMA journal_mode=WAL", (), |row| row.get::<_, String>(0)) {
            Ok(mode) if mode.eq_ignore_ascii_case("wal") => return Ok(()),
            Ok(mode) => {
                return Err(TicketError::new(
                    ErrorKind::Storage,
                    format!(
                        "failed to enable WAL journal mode on {} (got {mode:?})",
                        db_path.display()
                    ),
                ));
            }
            Err(rusqlite::Error::SqliteFailure(err, _)) if err.code == ErrorCode::DatabaseBusy => {
                last_busy = Some(err);
                std::thread::sleep(WAL_SWITCH_BACKOFF);
            }
            Err(err) => return Err(err.into()),
        }
    }
    Err(TicketError::new(
        ErrorKind::Storage,
        format!(
            "database {} stayed locked by another process while enabling WAL \
             (last error: {last_busy:?}) — retry once the other process has finished",
            db_path.display()
        ),
    ))
}

/// Map a `tickets` row onto [`Ticket`] (column names are looked up, so the
/// mapping fails loudly if the SELECT and the struct drift apart).
fn map_ticket(row: &Row<'_>) -> rusqlite::Result<Ticket> {
    let modified_at: String = row.get("modified_at")?;
    // TCK-0108: every write path and the v8 backfill populate the stamp; a
    // NULL only survives a raw insert (fixtures, a hand-edited database) —
    // read it as the backfill would have written it.
    let status_changed_at = row
        .get::<_, Option<String>>("status_changed_at")?
        .unwrap_or_else(|| modified_at.clone());
    Ok(Ticket {
        id: row.get("id")?,
        was: row.get("was")?,
        num: row.get("num")?,
        title: row.get("title")?,
        status: row.get("status")?,
        theme: row.get("theme")?,
        release: row.get("release")?,
        card_rank: row.get("card_rank")?,
        created_at: row.get("created_at")?,
        modified_at,
        closed_at: row.get("closed_at")?,
        status_changed_at,
        status_history: crate::model::decode_status_history(
            row.get::<_, Option<String>>("status_history")?.as_deref(),
        ),
        desc_hash: row.get("desc_hash")?,
        spec_hash: row.get("spec_hash")?,
        report_hash: row.get("report_hash")?,
        revision: row.get("revision")?,
        assignee: row.get("assignee")?,
        claimed_at: row.get("claimed_at")?,
        lease: leases::from_row(row)?,
        description: row.get("description")?,
        spec: row.get("spec")?,
        report: row.get("report")?,
        deleted_at: row.get("deleted_at")?,
    })
}

impl From<rusqlite::Error> for TicketError {
    fn from(err: rusqlite::Error) -> Self {
        TicketError::new(ErrorKind::Storage, format!("sqlite error: {err}"))
    }
}
