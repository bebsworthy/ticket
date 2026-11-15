//! Schema v1 DDL (verbatim from the TCK-0002 spec) and the forward-only
//! migration runner keyed on `PRAGMA user_version`.
//!
//! Rules (SPEC §5.1, CONVENTIONS): migrations are append-only — a shipped
//! entry is never edited or reordered, and destructive DDL (`DROP`,
//! `ALTER … DROP`) is forbidden. New steps get appended to
//! [`migrations`] and `STORAGE_SCHEMA_VERSION` is bumped to match.

use rusqlite::{Connection, TransactionBehavior};

use crate::consts::STORAGE_SCHEMA_VERSION;
use crate::error::{ErrorKind, TicketError};

use super::{fts, seeds};

/// Schema v1: all nine tables from the TCK-0002 spec, verbatim (including
/// the partial index `WHERE deleted_at IS NULL` and every CHECK/FK
/// constraint). `tickets` forward-references `themes(slug)` — SQLite
/// resolves foreign keys at DML time, so the table order is spec-exact and
/// safe inside one batch.
const SCHEMA_V1_DDL: &str = r#"
CREATE TABLE tickets (
  id TEXT PRIMARY KEY,             -- 'TCK-0042'
  num INTEGER NOT NULL,            -- 42, per-project counter
  title TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN
    ('idea','backlog','todo','doing','done','canceled')),
  theme TEXT REFERENCES themes(slug),
  release INTEGER,
  created_at TEXT NOT NULL,        -- ISO-8601 UTC, stored as text
  modified_at TEXT NOT NULL,
  closed_at TEXT,
  desc_hash TEXT NOT NULL,
  spec_hash TEXT NOT NULL,
  revision TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  spec TEXT NOT NULL DEFAULT '',
  deleted_at TEXT
);
CREATE INDEX idx_tickets_status ON tickets(status) WHERE deleted_at IS NULL;

CREATE TABLE themes (
  slug TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  description TEXT,
  color TEXT
);

CREATE TABLE blocks (              -- one edge, blocker blocks 'blocked'
  blocker TEXT NOT NULL REFERENCES tickets(id),
  blocked TEXT NOT NULL REFERENCES tickets(id),
  PRIMARY KEY (blocker, blocked)
);
CREATE TABLE related (             -- normalized: a < b
  a TEXT NOT NULL REFERENCES tickets(id),
  b TEXT NOT NULL REFERENCES tickets(id),
  PRIMARY KEY (a, b)
);

CREATE TABLE comments (
  id TEXT PRIMARY KEY,             -- 'c-000123'
  ticket TEXT NOT NULL REFERENCES tickets(id),
  date TEXT NOT NULL,
  target TEXT NOT NULL CHECK (target IN ('desc','spec')),
  target_revision TEXT NOT NULL,   -- desc_hash/spec_hash at comment time
  from_lc TEXT NOT NULL, to_lc TEXT NOT NULL,   -- 'L3-C1'
  src_text TEXT NOT NULL,
  text TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('open','closed')),
  drifted INTEGER NOT NULL DEFAULT 0,
  deleted_at TEXT
);

CREATE TABLE questions (
  id TEXT PRIMARY KEY,             -- 'q-000045'
  ticket TEXT NOT NULL REFERENCES tickets(id),
  date TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('open','answered','resolved')),
  question TEXT NOT NULL,
  answer_date TEXT,
  answer_text TEXT
);
CREATE TABLE suggestions (
  question TEXT NOT NULL REFERENCES questions(id) ON DELETE CASCADE,
  idx INTEGER NOT NULL,
  text TEXT NOT NULL,
  approved INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (question, idx)
);

CREATE TABLE counters (name TEXT PRIMARY KEY, value INTEGER NOT NULL);
-- names: 'ticket', 'comment', 'question' (global per project, zero-padded at render)

CREATE TABLE mirror_state (
  path TEXT PRIMARY KEY,           -- relative to project root, e.g. 'docs/tasks/TCK-0042-…/ticket.md'
  hash TEXT NOT NULL,              -- sha256 hex of last generated content
  generated_at TEXT NOT NULL,
  ticket_revision TEXT NOT NULL    -- ticket.revision when generated
);
"#;

/// The post-migration hook signature (seeds, backfills): runs inside the
/// step's own transaction. Widened from a bare `rusqlite::Result` when the
/// v2 FTS backfill (TCK-0016) needed the store's error type.
pub(crate) type PostFn = fn(&Connection) -> Result<(), TicketError>;

/// One migration step: apply `sql`, then run `post_fn` (seeds, backfills) —
/// both inside the same transaction that bumps `PRAGMA user_version` to
/// `version`.
pub(crate) struct Migration {
    /// Target `PRAGMA user_version` once this step has applied.
    pub(crate) version: u32,
    /// DDL/DML batch (append-only; never destructive).
    pub(crate) sql: &'static str,
    /// Optional post-migration hook, run inside the same transaction.
    pub(crate) post_fn: Option<PostFn>,
}

/// The ordered migration chain. The last entry's `version` must equal
/// [`STORAGE_SCHEMA_VERSION`] — enforced at runtime by [`migrate`] and
/// pinned by the integration tests.
pub(crate) fn migrations() -> &'static [Migration] {
    &[
        Migration {
            version: 1,
            sql: SCHEMA_V1_DDL,
            post_fn: Some(seeds::seed_v1),
        },
        Migration {
            // TCK-0016: the FTS5 table plus a backfill of every existing
            // non-deleted ticket through the same index helpers the live
            // write paths use (store/fts.rs owns both).
            version: 2,
            sql: fts::SCHEMA_V2_DDL,
            post_fn: Some(fts::backfill_v2),
        },
        Migration {
            // TCK-0031 perf budget: `ticket list`'s `ORDER BY num LIMIT ?`
            // had no index to walk, so every list scanned + sorted the
            // whole table (description/spec bodies included) — 440 ms on
            // the 10k fixture in RELEASE. The index turns the window into
            // an early-stopping scan. Append-only: one new index, no
            // destructive DDL.
            version: 3,
            sql: "CREATE INDEX IF NOT EXISTS idx_tickets_num ON tickets(num);",
            post_fn: None,
        },
        Migration {
            // TCK-0041: the importance axis — `tickets.priority` with the
            // same enum-CHECK shape as `status`. Existing rows backfill to
            // 'none' via the column DEFAULT (the ADD COLUMN runs it), and
            // old mirror files simply lack the `priority:` frontmatter
            // line, which imports as 'none' — no backfill hook needed.
            // Append-only: one added column, no destructive DDL.
            version: 4,
            sql: "ALTER TABLE tickets ADD COLUMN priority TEXT NOT NULL DEFAULT 'none' \
                  CHECK (priority IN ('urgent','high','medium','low','none'));",
            post_fn: None,
        },
        Migration {
            // TCK-0080: the per-column board order — `tickets.card_rank`, a
            // nullable lexicographic rank key meaningful within one open
            // status (the board column). NULL = unordered (closed statuses
            // never get one; ordering falls back to `num`/`closed_at`).
            // Closed statuses and the `done`/`canceled` columns stay
            // rank-free by decision (q-000019: closed sorts by `closed_at`
            // desc). The `priority` column is NOT dropped — append-only
            // rules forbid destructive DDL — it is orphaned: no surface
            // reads or writes it, so rows keep its 'none' default forever.
            // The backfill seeds every open-status row from `num` (spacing
            // 65536, zero-padded to width 12), so existing boards keep
            // their relative creation order and leave midpoints free.
            version: 5,
            sql: "ALTER TABLE tickets ADD COLUMN card_rank TEXT; \
                  CREATE INDEX IF NOT EXISTS idx_tickets_card_rank \
                  ON tickets(status, card_rank) WHERE deleted_at IS NULL;",
            post_fn: Some(backfill_v5),
        },
        Migration {
            // TCK-0086: task assets. File-authoritative (SPEC §5.3): the
            // bytes live only in the mirror file
            // `<task_dir>/<ID>-<slug>/assets/<filename>`; this table is the
            // metadata index (mime sniffed at add/import time, sha256 the
            // integrity anchor the sync engine verifies bytes against — the
            // database never holds a copy). The (ticket, filename) unique
            // index makes one live name per ticket a database invariant,
            // not just a convention; the counter seed rides the post hook
            // (seed_v1 is a shipped v1 hook and must not grow a counter).
            version: 6,
            // IF NOT EXISTS throughout: the v1-regression test (and any
            // partial-state crash) can re-run this step against a database
            // that already carries the table — the same idempotence shape
            // the v3/v5 index steps use.
            sql: "CREATE TABLE IF NOT EXISTS assets (\n\
                  \x20 id TEXT PRIMARY KEY,\n\
                  \x20 ticket TEXT NOT NULL REFERENCES tickets(id),\n\
                  \x20 filename TEXT NOT NULL,\n\
                  \x20 mime TEXT NOT NULL,\n\
                  \x20 size INTEGER NOT NULL,\n\
                  \x20 sha256 TEXT NOT NULL,\n\
                  \x20 caption TEXT,\n\
                  \x20 created_at TEXT NOT NULL,\n\
                  \x20 deleted_at TEXT\n\
                  );\n\
                  CREATE INDEX IF NOT EXISTS idx_assets_ticket \
                  ON assets(ticket) WHERE deleted_at IS NULL;\n\
                  CREATE UNIQUE INDEX IF NOT EXISTS idx_assets_ticket_filename \
                  ON assets(ticket, filename) WHERE deleted_at IS NULL;",
            post_fn: Some(seed_v6),
        },
        Migration {
            // TCK-0106: question revision. `questions.revised_at` is the
            // last `reopen` stamp (NULL = never reopened) — the marker that
            // a decision changed after it was resolved. One nullable
            // column, no backfill; append-only.
            version: 7,
            sql: "ALTER TABLE questions ADD COLUMN revised_at TEXT;",
            post_fn: None,
        },
        Migration {
            // TCK-0108: time in status. `tickets.status_changed_at` is when
            // the ticket entered its current status — stamped by every
            // status change, mirrored and revision-covered (q-000028). The
            // backfill (q-000029) uses `modified_at`, except closed rows,
            // whose `closed_at` IS the moment they entered their status
            // (the two coincide on close — q-000031). Nullable at the DDL
            // level only (ADD COLUMN cannot carry a non-constant default);
            // every write path populates it.
            version: 8,
            sql: "ALTER TABLE tickets ADD COLUMN status_changed_at TEXT; \
                  UPDATE tickets SET status_changed_at = COALESCE(closed_at, modified_at);",
            post_fn: None,
        },
        Migration {
            // TCK-0116: parent tickets. One parent per ticket, stored ONCE
            // on the child (`child` PRIMARY KEY); `children` is derived on
            // read through the `parent` index (the list rows aggregate by
            // it). Links live outside the revision, so no backfill and no
            // ticket-row change; append-only.
            version: 9,
            sql: "CREATE TABLE IF NOT EXISTS parents (\n\
                  \x20 child TEXT PRIMARY KEY REFERENCES tickets(id),\n\
                  \x20 parent TEXT NOT NULL REFERENCES tickets(id)\n\
                  );\n\
                  CREATE INDEX IF NOT EXISTS idx_parents_parent ON parents(parent);",
            post_fn: None,
        },
        Migration {
            // TCK-0116: `mirror_parents` is mirror bookkeeping beside
            // `mirror_state`: the `parent:` value last WRITTEN to each
            // ticket's ticket.md ('' = bare line), so the importer can tell
            // a hand edit of the line from a DB-side parent change the file
            // has not caught up with yet. Its own step because databases
            // already reached v9 without it; IF NOT EXISTS keeps it a no-op
            // where a pre-release v9 created it.
            version: 10,
            sql: "CREATE TABLE IF NOT EXISTS mirror_parents (\n\
                  \x20 ticket TEXT PRIMARY KEY,\n\
                  \x20 parent TEXT NOT NULL\n\
                  );",
            post_fn: None,
        },
        Migration {
            // TCK-0118: status history. `tickets.status_history` holds every
            // status the ticket entered, oldest first, as space-separated
            // `status@timestamp` tokens — mirrored (`history:`) and
            // revision-covered like `status_changed_at`. No backfill: NULL
            // marks a legacy ticket (nothing recorded); its first status
            // change seeds the history with the status it was leaving
            // (at its `status_changed_at`) before appending the new one.
            version: 11,
            sql: "ALTER TABLE tickets ADD COLUMN status_history TEXT;",
            post_fn: None,
        },
        Migration {
            // TCK-0128: hash ids. `ticket_aliases` is the permanent,
            // append-only old→new map `ticket migrate ids` wrote (TCK-0128,
            // since removed; one alias per migrated ticket; mirrored as
            // `was:`). No FK on
            // `new_id`: an alias outlives a purge of its target and then
            // answers NotFound with the canonical id. `num` is demoted to a
            // local sequence, so ordering moves to `(created_at, id)` —
            // `idx_tickets_num` is orphaned, not dropped (append-only).
            version: 12,
            sql: "CREATE TABLE IF NOT EXISTS ticket_aliases (\n\
                  \x20 old_id TEXT PRIMARY KEY,\n\
                  \x20 new_id TEXT NOT NULL,\n\
                  \x20 migrated_at TEXT NOT NULL\n\
                  );\n\
                  CREATE UNIQUE INDEX IF NOT EXISTS idx_ticket_aliases_new \
                  ON ticket_aliases(new_id);\n\
                  CREATE INDEX IF NOT EXISTS idx_tickets_created ON tickets(created_at, id);",
            post_fn: None,
        },
        Migration {
            // TCK-0131: the discussion event log. `discussion_events` is the
            // per-ticket event SET mirrored as `discussion.jsonl` (the
            // canonical line kept verbatim, `entity` = the comment/question
            // id it acts on); the comment/question rows become a cache of
            // its fold. `discussion_aliases` maps the legacy sequential ids
            // (`c-000123`, `q-000045`) to the random ones. `created_at` +
            // `created_n` carry each row's add stamp (the creation order
            // `ORDER BY id` used to give) — added by the post hook only when
            // absent, so a re-run (the v1-regression test, a partial-state
            // crash) stays idempotent like the IF NOT EXISTS DDL. The post
            // hook then re-keys every
            // legacy row and synthesizes the minimal events that fold back
            // to it (`store::discussion::backfill_tx`).
            version: 13,
            sql: "CREATE TABLE IF NOT EXISTS discussion_events (\n\
                  \x20 ticket TEXT NOT NULL,\n\
                  \x20 eid TEXT NOT NULL,\n\
                  \x20 entity TEXT NOT NULL,\n\
                  \x20 at TEXT NOT NULL,\n\
                  \x20 n INTEGER NOT NULL,\n\
                  \x20 op TEXT NOT NULL,\n\
                  \x20 line TEXT NOT NULL,\n\
                  \x20 PRIMARY KEY (ticket, eid)\n\
                  );\n\
                  CREATE INDEX IF NOT EXISTS idx_discussion_events_order \
                  ON discussion_events(ticket, at, n, eid);\n\
                  CREATE INDEX IF NOT EXISTS idx_discussion_events_entity \
                  ON discussion_events(ticket, entity);\n\
                  CREATE TABLE IF NOT EXISTS discussion_aliases (\n\
                  \x20 ticket TEXT NOT NULL,\n\
                  \x20 old TEXT NOT NULL,\n\
                  \x20 new TEXT NOT NULL,\n\
                  \x20 PRIMARY KEY (ticket, old)\n\
                  );",
            post_fn: Some(super::discussion::backfill_v13),
        },
        Migration {
            // TCK-0132: mirror bookkeeping beside `mirror_parents`. Link and
            // tombstone ops never move the revision, so the importer needs
            // the values last GENERATED into each ticket.md to tell a hand
            // edit from a DB-side change the file has not caught up with:
            // `mirror_lines` holds the `blocks:`/`related:` lists (space
            // separated) and the `deleted:` stamp ('' = none) per ticket;
            // `mirror_themes` the last generated `_themes/<slug>.toml`
            // fields per slug (the 3-way baseline of the theme registry
            // mirror). No backfill: no baseline means "the database is the
            // baseline" until the next regeneration records one.
            version: 14,
            sql: "CREATE TABLE IF NOT EXISTS mirror_lines (\n\
                  \x20 ticket TEXT PRIMARY KEY,\n\
                  \x20 blocks TEXT NOT NULL,\n\
                  \x20 related TEXT NOT NULL,\n\
                  \x20 deleted TEXT NOT NULL\n\
                  );\n\
                  CREATE TABLE IF NOT EXISTS mirror_themes (\n\
                  \x20 slug TEXT PRIMARY KEY,\n\
                  \x20 name TEXT NOT NULL,\n\
                  \x20 description TEXT,\n\
                  \x20 color TEXT\n\
                  );",
            post_fn: None,
        },
        Migration {
            // TCK-0134: branch checkouts and pulls. `mirror_meta` is a tiny
            // key/value table for mirror-wide state (`git.reconciled`,
            // `git.checked`, `git.pause`, `task_dir.mtime_ns`);
            // `mirror_history` keeps the newest `MIRROR_HISTORY_KEEP`
            // generations of each ticket's `ticket.md`/`spec.md`/
            // `history.log` (hash + generation time), so a checkout that
            // restores our own older output is recognized as a REGRESSED
            // file instead of a hand edit. No backfill: generations recorded
            // from here on.
            version: 15,
            sql: "CREATE TABLE IF NOT EXISTS mirror_meta (\n\
                  \x20 key TEXT PRIMARY KEY,\n\
                  \x20 value TEXT NOT NULL\n\
                  );\n\
                  CREATE TABLE IF NOT EXISTS mirror_history (\n\
                  \x20 ticket TEXT NOT NULL,\n\
                  \x20 name TEXT NOT NULL,\n\
                  \x20 hash TEXT NOT NULL,\n\
                  \x20 generated_at TEXT NOT NULL,\n\
                  \x20 PRIMARY KEY (ticket, name, hash)\n\
                  );",
            post_fn: None,
        },
        Migration {
            // TCK-0137: actors and the assignee. `tickets.assignee` (NULL =
            // unassigned; set atomically with `doing` by `claim`);
            // `comments.actor` and the question actors are the fold of the
            // discussion events' `by` (the creator of a ticket is its first
            // status-history entry's actor — no column). No backfill:
            // everything written before is NULL = unknown.
            version: 16,
            sql: "ALTER TABLE tickets ADD COLUMN assignee TEXT;\n\
                  ALTER TABLE comments ADD COLUMN actor TEXT;\n\
                  ALTER TABLE questions ADD COLUMN asked_by TEXT;\n\
                  ALTER TABLE questions ADD COLUMN answered_by TEXT;\n\
                  ALTER TABLE questions ADD COLUMN resolved_by TEXT;\n\
                  ALTER TABLE questions ADD COLUMN revised_by TEXT;",
            post_fn: None,
        },
        Migration {
            // TCK-0138: the parallel work plan — one per project, database
            // only (never mirrored). `plan_streams` (name, plan order, the
            // stream claim), `plan_stream_after` (stream-to-stream
            // ordering — never a `blocks` link), `plan_items` (each
            // stream's ordered tickets; a ticket sits in at most one
            // stream, and a purge drops its item through the cascade).
            // IF NOT EXISTS keeps the schema-regression re-runs idempotent.
            version: 17,
            sql: "CREATE TABLE IF NOT EXISTS plan_streams (\n\
                  \x20 name TEXT PRIMARY KEY,\n\
                  \x20 position INTEGER NOT NULL,\n\
                  \x20 claimed_by TEXT,\n\
                  \x20 claimed_at TEXT\n\
                  );\n\
                  CREATE TABLE IF NOT EXISTS plan_stream_after (\n\
                  \x20 stream TEXT NOT NULL REFERENCES plan_streams(name) ON DELETE CASCADE,\n\
                  \x20 \"after\" TEXT NOT NULL REFERENCES plan_streams(name) ON DELETE CASCADE,\n\
                  \x20 PRIMARY KEY (stream, \"after\")\n\
                  );\n\
                  CREATE TABLE IF NOT EXISTS plan_items (\n\
                  \x20 stream TEXT NOT NULL REFERENCES plan_streams(name) ON DELETE CASCADE,\n\
                  \x20 position INTEGER NOT NULL,\n\
                  \x20 ticket_id TEXT NOT NULL UNIQUE REFERENCES tickets(id) ON DELETE CASCADE,\n\
                  \x20 PRIMARY KEY (stream, position)\n\
                  );",
            post_fn: None,
        },
        Migration {
            // TCK-stcf: the owner of every FTS row by rowid. `fts.ticket_id`
            // is UNINDEXED, so deleting a ticket's rows scanned the whole
            // index on every reindex (fresh-database adoption went
            // quadratic). The store's FTS helpers keep the map; existing
            // rows backfill here (OR REPLACE: a regressed database may hold
            // stale map rows). IF NOT EXISTS keeps the schema-regression
            // re-runs idempotent.
            version: 18,
            sql: "CREATE TABLE IF NOT EXISTS fts_rows (\n\
                  \x20 fts_rowid INTEGER PRIMARY KEY,\n\
                  \x20 ticket_id TEXT NOT NULL\n\
                  );\n\
                  CREATE INDEX IF NOT EXISTS idx_fts_rows_ticket ON fts_rows(ticket_id);\n\
                  INSERT OR REPLACE INTO fts_rows (fts_rowid, ticket_id) \
                  SELECT rowid, ticket_id FROM fts;",
            post_fn: None,
        },
    ]
}

/// The v6 counter seed (TCK-0086): the `asset` counter row. Idempotent, and
/// deliberately NOT folded into `seed_v1` — shipped migration hooks never
/// change (append-only rules), so each new counter seeds in its own step.
fn seed_v6(conn: &Connection) -> Result<(), TicketError> {
    conn.execute(
        "INSERT OR IGNORE INTO counters (name, value) VALUES ('asset', 0)",
        (),
    )?;
    Ok(())
}

/// The v5 rank backfill (TCK-0080): every non-deleted row in an open status
/// gets `card_rank = zero-padded (num + 1) * 65536`, so lexicographic order
/// equals the historical creation order within each column and leaves
/// 65536 insert slots between adjacent tickets. Pure SQL — no rank-key
/// math needed for an evenly spaced seeding.
fn backfill_v5(conn: &Connection) -> Result<(), TicketError> {
    conn.execute(
        "UPDATE tickets SET card_rank = printf('%012d', (num + 1) * 65536) \
         WHERE deleted_at IS NULL \
         AND status IN ('idea','backlog','todo','doing')",
        (),
    )?;
    Ok(())
}

/// Apply every migration whose version is above the database's
/// `PRAGMA user_version`, one transaction per step (DDL + seeds + version
/// bump commit together or not at all). Idempotent: an up-to-date database
/// is left untouched. Fails cleanly if the database ends on a version this
/// build does not expect (e.g. created by a newer release).
///
/// Each step's transaction is `BEGIN IMMEDIATE` and re-reads
/// `user_version` **inside** it: two processes racing the first open of a
/// not-yet-migrated database serialize on SQLite's write lock; the loser
/// then sees the winner's committed `user_version`, skips the DDL, and both
/// opens succeed (TCK-0002 verifier Run 2 finding 1, fixed here — the
/// outside read alone let the loser error with "table … already exists").
pub(crate) fn migrate(conn: &mut Connection) -> Result<(), TicketError> {
    let mut current = user_version(conn)?;
    for step in migrations() {
        if step.version <= current {
            continue;
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Re-check under the write lock: a concurrent opener may have
        // committed this very step between the outside read and now.
        let inside = user_version(&tx)?;
        if step.version <= inside {
            // Nothing to do — commit the empty transaction and move on.
            tx.commit()?;
            current = inside;
            continue;
        }
        tx.execute_batch(step.sql)?;
        if let Some(post) = step.post_fn {
            post(&tx)?;
        }
        tx.pragma_update(None, "user_version", i64::from(step.version))?;
        tx.commit()?;
        current = step.version;
    }
    if current != STORAGE_SCHEMA_VERSION {
        return Err(TicketError::new(
            ErrorKind::Storage,
            format!(
                "database schema version ({current}) does not match this build's storage \
                 schema version ({STORAGE_SCHEMA_VERSION}); the database was created by a \
                 different release of ticket — run the matching binary before touching it"
            ),
        ));
    }
    Ok(())
}

/// Read `PRAGMA user_version` (0 on a fresh/empty database).
pub(crate) fn user_version(conn: &Connection) -> Result<u32, TicketError> {
    let version: i64 = conn.query_row("PRAGMA user_version", (), |row| row.get(0))?;
    u32::try_from(version).map_err(|_| {
        TicketError::new(
            ErrorKind::Storage,
            format!("PRAGMA user_version is out of range: {version}"),
        )
    })
}
