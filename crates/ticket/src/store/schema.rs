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
/// pinned by this module's tests.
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
            // TCK-0086: task assets. File-authoritative (SPEC §4.6): the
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
        Migration {
            // TCK-97av: the rich question model — the fold of the
            // `question.add` body's new keys. No column backfill: no event
            // written before carries them, so NULL/0 is their fold.
            // `default` is a SQL keyword, hence `_option`. The question's
            // index row now also holds its option texts, so the hook
            // re-indexes every live ticket that has an option (the others'
            // rows are unchanged).
            version: 19,
            sql: "ALTER TABLE questions ADD COLUMN context TEXT;\n\
                  ALTER TABLE questions ADD COLUMN recommended_option INTEGER;\n\
                  ALTER TABLE questions ADD COLUMN default_option INTEGER;\n\
                  ALTER TABLE questions ADD COLUMN blocking INTEGER NOT NULL DEFAULT 0;\n\
                  ALTER TABLE questions ADD COLUMN multiple INTEGER NOT NULL DEFAULT 0;\n\
                  ALTER TABLE suggestions ADD COLUMN detail TEXT;",
            post_fn: Some(fts::reindex_option_texts_v19),
        },
        Migration {
            // TCK-sydn: the fold of `question.edit` — when and by whom a
            // question was last reworded. No backfill: no edit event exists
            // before this level.
            version: 20,
            sql: "ALTER TABLE questions ADD COLUMN edited_at TEXT;\n\
                  ALTER TABLE questions ADD COLUMN edited_by TEXT;",
            post_fn: None,
        },
        Migration {
            // TCK-6cbv: the fold of `question.clarify` — the standing
            // request for more context (stamp, note, actor). Not indexed
            // (a request, not content). No backfill: no clarify event
            // exists before this level.
            version: 21,
            sql: "ALTER TABLE questions ADD COLUMN clarify_at TEXT;\n\
                  ALTER TABLE questions ADD COLUMN clarify_note TEXT;\n\
                  ALTER TABLE questions ADD COLUMN clarify_by TEXT;",
            post_fn: None,
        },
        Migration {
            // TCK-5yyv: the asset event log. `asset_events` is the
            // per-ticket event SET mirrored as `assets.jsonl` (the canonical
            // line kept verbatim, `entity` = the asset id); the asset rows
            // become a cache of its fold, mime aside. `asset_aliases` maps
            // the per-database counter ids (`a-000012`) to the hash ids;
            // `asset_names` holds the names an asset had before a rename.
            // `version` counts its byte versions, `updated_at`/`updated_by`
            // are its last event, `created_n` the add's tie-break (with
            // `created_at`, the order `ORDER BY id` used to give). The hook
            // re-keys every row and synthesizes the events that fold back to
            // it (`store::assets::backfill_v22`). No file is touched.
            version: 22,
            sql: "CREATE TABLE IF NOT EXISTS asset_events (\n\
                  \x20 ticket TEXT NOT NULL,\n\
                  \x20 eid TEXT NOT NULL,\n\
                  \x20 entity TEXT NOT NULL,\n\
                  \x20 at TEXT NOT NULL,\n\
                  \x20 n INTEGER NOT NULL,\n\
                  \x20 op TEXT NOT NULL,\n\
                  \x20 line TEXT NOT NULL,\n\
                  \x20 PRIMARY KEY (ticket, eid)\n\
                  );\n\
                  CREATE INDEX IF NOT EXISTS idx_asset_events_order \
                  ON asset_events(ticket, at, n, eid);\n\
                  CREATE INDEX IF NOT EXISTS idx_asset_events_entity \
                  ON asset_events(entity);\n\
                  CREATE TABLE IF NOT EXISTS asset_aliases (\n\
                  \x20 alias TEXT PRIMARY KEY,\n\
                  \x20 id TEXT NOT NULL\n\
                  );\n\
                  CREATE INDEX IF NOT EXISTS idx_asset_aliases_id ON asset_aliases(id);\n\
                  CREATE TABLE IF NOT EXISTS asset_names (\n\
                  \x20 ticket TEXT NOT NULL,\n\
                  \x20 name TEXT NOT NULL,\n\
                  \x20 asset TEXT NOT NULL,\n\
                  \x20 since TEXT NOT NULL,\n\
                  \x20 PRIMARY KEY (ticket, name, asset)\n\
                  );\n\
                  CREATE INDEX IF NOT EXISTS idx_asset_names_asset ON asset_names(asset);\n\
                  ALTER TABLE assets ADD COLUMN version INTEGER NOT NULL DEFAULT 1;\n\
                  ALTER TABLE assets ADD COLUMN updated_at TEXT;\n\
                  ALTER TABLE assets ADD COLUMN updated_by TEXT;\n\
                  ALTER TABLE assets ADD COLUMN created_n INTEGER NOT NULL DEFAULT 0;",
            post_fn: Some(super::assets::backfill_v22),
        },
        Migration {
            // TCK-218a: the idempotency keys of `task new --key`.
            // Database-only: one key per ticket, gone with a purge. No
            // backfill: no ticket was created with a key before this level.
            version: 23,
            sql: "CREATE TABLE IF NOT EXISTS ticket_keys (\n\
                  \x20 key TEXT PRIMARY KEY,\n\
                  \x20 ticket TEXT NOT NULL UNIQUE\n\
                  );",
            post_fn: None,
        },
        Migration {
            // TCK-s19b: the status notes of the discussion log (v3 lines,
            // which a build below this level cannot read).
            version: 24,
            sql: "CREATE INDEX IF NOT EXISTS idx_discussion_events_status_note \
                  ON discussion_events(ticket, at, n, eid) WHERE op = 'status.note';",
            post_fn: None,
        },
        Migration {
            // TCK-6whs: since when a ticket is held, and the claim's lease.
            // Database-only. A ticket already held is held since it entered
            // its status, the closest stamp there is; no lease exists
            // before this level.
            version: 25,
            sql: "ALTER TABLE tickets ADD COLUMN claimed_at TEXT;\n\
                  ALTER TABLE tickets ADD COLUMN lease_ttl INTEGER;\n\
                  ALTER TABLE tickets ADD COLUMN lease_expires_at TEXT;\n\
                  UPDATE tickets SET claimed_at = status_changed_at WHERE assignee IS NOT NULL;",
            post_fn: None,
        },
        Migration {
            // TCK-sscm: the marks of `ticket changes`, one per reader.
            // Database-only; no backfill: nobody has looked before this level.
            version: 26,
            sql: "CREATE TABLE IF NOT EXISTS change_marks (\n\
                  \x20 reader TEXT PRIMARY KEY,\n\
                  \x20 at TEXT NOT NULL,\n\
                  \x20 state TEXT NOT NULL\n\
                  );",
            post_fn: None,
        },
        Migration {
            // TCK-z7vr: the implementation report. Every existing ticket has
            // an empty one, so the hash default is `doc_hash("")` (pinned by
            // a test) and no stored revision moves (hashes.rs).
            version: 27,
            sql: "ALTER TABLE tickets ADD COLUMN report TEXT NOT NULL DEFAULT '';\n\
                  ALTER TABLE tickets ADD COLUMN report_hash TEXT NOT NULL \
                  DEFAULT 'e3b0c44298fc1c14';",
            post_fn: None,
        },
        Migration {
            // TCK-5mw7: the document of a comment `target` cannot name (its
            // CHECK knows `desc` and `spec` only): `report`, with `target`
            // 'spec'. NULL = `target`, which is every earlier comment.
            version: 28,
            sql: "ALTER TABLE comments ADD COLUMN doc TEXT;",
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
pub(crate) fn migrate(conn: &mut Connection) -> Result<(), TicketError> {
    let current = apply_steps(conn, migrations())?;
    if current != STORAGE_SCHEMA_VERSION {
        return Err(version_mismatch(current));
    }
    Ok(())
}

/// A database at a schema version this build does not know.
pub(crate) fn version_mismatch(current: u32) -> TicketError {
    TicketError::new(
        ErrorKind::Storage,
        format!(
            "database schema version ({current}) does not match this build's storage \
             schema version ({STORAGE_SCHEMA_VERSION}); the database was created by a \
             different release of ticket — run the matching binary before touching it"
        ),
    )
}

/// The migration loop behind [`migrate`], over any prefix of the chain (the
/// test-support constructor and the prefix matrix stop early). Returns the
/// `user_version` the database ends on; checking it is the caller's job.
///
/// Each step's transaction is `BEGIN IMMEDIATE` and re-reads
/// `user_version` **inside** it: two processes racing the first open of a
/// not-yet-migrated database serialize on SQLite's write lock; the loser
/// then sees the winner's committed `user_version`, skips the DDL, and both
/// opens succeed (TCK-0002 verifier Run 2 finding 1, fixed here — the
/// outside read alone let the loser error with "table … already exists").
pub(crate) fn apply_steps(conn: &mut Connection, steps: &[Migration]) -> Result<u32, TicketError> {
    let mut current = user_version(conn)?;
    for step in steps {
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
    Ok(current)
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

#[cfg(test)]
mod tests {
    //! The prefix migration matrix (TCK-zx2w): every genuine prefix state
    //! `0..len`, seeded with rows valid at that level, migrates to a schema
    //! identical to a fresh one, keeps its rows, honors each later step's
    //! data promise, and ends with a consistent FTS index. A new migration
    //! is covered by (a), (c) and the survival checks without touching this
    //! module; only its own data promise needs a line in `step_promises`.

    use rusqlite::{params, Connection};

    use super::{apply_steps, migrate, migrations, user_version};
    use crate::consts::STORAGE_SCHEMA_VERSION;
    use crate::error::ErrorKind;
    use crate::hashes::doc_hash;
    use crate::store::fts;

    const CREATED: &str = "2026-01-02T03:04:05Z";
    const MODIFIED: &str = "2026-01-03T03:04:05Z";
    const CLOSED: &str = "2026-01-04T03:04:05Z";
    const DELETED: &str = "2026-01-05T03:04:05Z";

    /// A connection set up the way `Store::open` sets one up (in memory:
    /// no WAL, which does not change the schema or the data).
    fn conn_at(n: usize) -> Connection {
        let mut conn = Connection::open_in_memory().expect("open");
        conn.execute_batch("PRAGMA foreign_keys=ON;").expect("fks");
        let reached = apply_steps(&mut conn, &migrations()[..n]).expect("prefix");
        assert_eq!(reached as usize, n, "prefix {n}");
        conn
    }

    fn schema_dump(conn: &Connection) -> Vec<(String, String, String, Option<String>)> {
        conn.prepare("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY 1, 2")
            .expect("prepare")
            .query_map((), |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("query")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("rows")
    }

    fn table_exists(conn: &Connection, table: &str) -> bool {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            params![table],
            |row| row.get(0),
        )
        .expect("exists")
    }

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), (), |row| {
            row.get(0)
        })
        .expect("count")
    }

    fn titles(conn: &Connection) -> Vec<(String, String)> {
        conn.prepare("SELECT id, title FROM tickets ORDER BY id")
            .expect("prepare")
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("rows")
    }

    /// The tables whose row counts must survive every upgrade (`counters`
    /// gains the v6 `asset` row; its promise is checked in (b)).
    const SURVIVING: &[&str] = &[
        "tickets",
        "themes",
        "comments",
        "questions",
        "suggestions",
        "assets",
        "parents",
        "plan_streams",
        "plan_items",
    ];

    fn surviving_counts(conn: &Connection) -> Vec<(&'static str, i64)> {
        SURVIVING
            .iter()
            .filter(|table| table_exists(conn, table))
            .map(|table| (*table, count(conn, table)))
            .collect()
    }

    /// The seeded ticket ids: legacy sequential before hash ids (v12).
    fn ids(n: usize) -> [&'static str; 3] {
        if n < 12 {
            ["TCK-0001", "TCK-0002", "TCK-0003"]
        } else {
            ["TCK-k3v9", "TCK-m7qd", "TCK-w2hx"]
        }
    }

    /// Raw rows valid at schema `n`, each column set the way that level's
    /// write path set it: an open, a closed and a soft-deleted ticket; a
    /// legacy comment and a question with one suggestion below v13; an
    /// asset from v6; a parent edge from v9; a plan stream from v17; and,
    /// from v2, the index rows those writes maintained.
    fn seed(conn: &Connection, n: usize) {
        if n == 0 {
            return; // no tables yet
        }
        let [open, closed, deleted] = ids(n);
        // (id, num, title, status, closed_at, deleted_at, description, spec)
        let tickets = [
            (
                open,
                1,
                "Open zorglub ticket",
                "doing",
                None,
                None,
                "Open body.\n\nSecond paragraph.\n",
                "Open spec.\n",
            ),
            (
                closed,
                2,
                "Closed smurf ticket",
                "done",
                Some(CLOSED),
                None,
                "Closed body.\n",
                "",
            ),
            (
                deleted,
                3,
                "Deleted tombstone ticket",
                "todo",
                None,
                Some(DELETED),
                "Deleted body.\n",
                "Deleted spec.\n",
            ),
        ];
        for (id, num, title, status, closed_at, deleted_at, description, spec) in tickets {
            conn.execute(
                "INSERT INTO tickets (id, num, title, status, theme, release, created_at, \
                 modified_at, closed_at, desc_hash, spec_hash, revision, description, spec, \
                 deleted_at) VALUES (?1, ?2, ?3, ?4, 'core', NULL, ?5, ?6, ?7, ?8, ?9, ?10, \
                 ?11, ?12, ?13)",
                params![
                    id,
                    num,
                    title,
                    status,
                    CREATED,
                    MODIFIED,
                    closed_at,
                    doc_hash(description),
                    doc_hash(spec),
                    doc_hash(&format!("{id} revision")),
                    description,
                    spec,
                    deleted_at,
                ],
            )
            .expect("ticket");
            let open_lane = closed_at.is_none();
            if n >= 5 && open_lane && deleted_at.is_none() {
                conn.execute(
                    "UPDATE tickets SET card_rank = ?1 WHERE id = ?2",
                    params![format!("{:012}", num * 1000), id],
                )
                .expect("rank");
            }
            if n >= 8 {
                conn.execute(
                    "UPDATE tickets SET status_changed_at = ?1 WHERE id = ?2",
                    params![closed_at.unwrap_or(MODIFIED), id],
                )
                .expect("status_changed_at");
            }
            if n >= 11 {
                conn.execute(
                    "UPDATE tickets SET status_history = ?1 WHERE id = ?2",
                    params![format!("{status}@{}", closed_at.unwrap_or(MODIFIED)), id],
                )
                .expect("status_history");
            }
        }
        if n >= 16 {
            conn.execute(
                "UPDATE tickets SET assignee = 'alice' WHERE id = ?1",
                params![open],
            )
            .expect("assignee");
        }
        conn.execute("UPDATE counters SET value = 3 WHERE name = 'ticket'", ())
            .expect("ticket counter");

        if n < 13 {
            conn.execute(
                "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, \
                 to_lc, src_text, text, status) VALUES ('c-000001', ?1, ?2, 'desc', ?3, \
                 'L1-C1', 'L1-C4', 'Open', 'legacy gargle comment', 'open')",
                params![
                    open,
                    MODIFIED,
                    doc_hash("Open body.\n\nSecond paragraph.\n")
                ],
            )
            .expect("comment");
            conn.execute(
                "INSERT INTO questions (id, ticket, date, status, question, answer_date, \
                 answer_text) VALUES ('q-000001', ?1, ?2, 'answered', 'Legacy wibble question?', \
                 ?2, 'Answered wobble')",
                params![open, MODIFIED],
            )
            .expect("question");
            conn.execute(
                "INSERT INTO suggestions (question, idx, text, approved) \
                 VALUES ('q-000001', 0, 'yes', 1)",
                (),
            )
            .expect("suggestion");
            conn.execute(
                "UPDATE counters SET value = 1 WHERE name IN ('comment', 'question')",
                (),
            )
            .expect("discussion counters");
        }
        if n >= 6 {
            conn.execute(
                "INSERT INTO assets (id, ticket, filename, mime, size, sha256, caption, \
                 created_at) VALUES ('a-000001', ?1, 'diagram.png', 'image/png', 4, ?2, \
                 'Flubber diagram', ?3)",
                params![open, doc_hash("png!"), MODIFIED],
            )
            .expect("asset");
            conn.execute("UPDATE counters SET value = 1 WHERE name = 'asset'", ())
                .expect("asset counter");
        }
        if n >= 9 {
            conn.execute(
                "INSERT INTO parents (child, parent) VALUES (?1, ?2)",
                params![closed, open],
            )
            .expect("parent");
        }
        if n >= 17 {
            conn.execute_batch("INSERT INTO plan_streams (name, position) VALUES ('A', 0);")
                .expect("stream");
            conn.execute(
                "INSERT INTO plan_items (stream, position, ticket_id) VALUES ('A', 0, ?1)",
                params![open],
            )
            .expect("plan item");
        }
        if n >= 2 {
            seed_fts(conn, n);
        }
    }

    /// The index rows the write paths of level `n` kept for the seeded
    /// live tickets (tombstones have none), plus the v18 owner map.
    fn seed_fts(conn: &Connection, n: usize) {
        let [open, closed, _] = ids(n);
        let mut rows: Vec<(&str, &str, String)> = vec![
            (open, fts::SOURCE_TITLE, "Open zorglub ticket".into()),
            (closed, fts::SOURCE_TITLE, "Closed smurf ticket".into()),
        ];
        for body in fts::chunk_body("Open body.\n\nSecond paragraph.\n") {
            rows.push((open, fts::SOURCE_DESC, body));
        }
        for body in fts::chunk_body("Open spec.\n") {
            rows.push((open, fts::SOURCE_SPEC, body));
        }
        for body in fts::chunk_body("Closed body.\n") {
            rows.push((closed, fts::SOURCE_DESC, body));
        }
        if n < 13 {
            rows.push((open, fts::SOURCE_COMMENT, "legacy gargle comment".into()));
            rows.push((
                open,
                fts::SOURCE_QUESTION,
                "Legacy wibble question?\n\nAnswered wobble".into(),
            ));
        }
        if n >= 6 {
            rows.push((
                open,
                fts::SOURCE_ASSET,
                "diagram.png\nFlubber diagram".into(),
            ));
        }
        for (ticket, source, body) in rows {
            conn.execute(
                "INSERT INTO fts (ticket_id, source, body) VALUES (?1, ?2, ?3)",
                params![ticket, source, body],
            )
            .expect("fts row");
            if n >= 18 {
                conn.execute(
                    "INSERT INTO fts_rows (fts_rowid, ticket_id) VALUES (?1, ?2)",
                    params![conn.last_insert_rowid(), ticket],
                )
                .expect("fts_rows");
            }
        }
    }

    fn matching(conn: &Connection, query: &str) -> Vec<String> {
        conn.prepare("SELECT DISTINCT ticket_id FROM fts WHERE fts MATCH ?1 ORDER BY 1")
            .expect("prepare")
            .query_map(params![query], |row| row.get(0))
            .expect("query")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("rows")
    }

    /// (b): the data promise of every step above `n`.
    fn step_promises(conn: &Connection, n: usize) {
        let [open, closed, deleted] = ids(n);
        let seeded = n >= 1;
        if n < 2 && seeded {
            assert_eq!(matching(conn, "zorglub"), [open], "v2 backfill, n={n}");
            assert_eq!(matching(conn, "smurf"), [closed], "v2 backfill, n={n}");
            assert!(
                matching(conn, "tombstone").is_empty(),
                "v2 skips tombstones, n={n}"
            );
        }
        if n < 5 && seeded {
            let rank = |id: &str| -> Option<String> {
                conn.query_row(
                    "SELECT card_rank FROM tickets WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .expect("rank")
            };
            assert_eq!(rank(open).as_deref(), Some("000000131072"), "v5, n={n}");
            assert_eq!(rank(closed), None, "v5 closed, n={n}");
            assert_eq!(rank(deleted), None, "v5 tombstone, n={n}");
        }
        if n < 6 {
            let asset: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM counters WHERE name = 'asset'",
                    (),
                    |row| row.get(0),
                )
                .expect("asset counter");
            assert_eq!(asset, 1, "v6 asset counter, n={n}");
        }
        if n < 8 && seeded {
            let off: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM tickets WHERE status_changed_at IS NOT \
                     COALESCE(closed_at, modified_at)",
                    (),
                    |row| row.get(0),
                )
                .expect("status_changed_at");
            assert_eq!(off, 0, "v8 status_changed_at, n={n}");
        }
        if n < 13 && seeded {
            let comment: String = conn
                .query_row("SELECT id FROM comments", (), |row| row.get(0))
                .expect("comment");
            let question: String = conn
                .query_row("SELECT id FROM questions", (), |row| row.get(0))
                .expect("question");
            assert!(
                crate::discussion::is_hash_id(&comment),
                "v13 {comment}, n={n}"
            );
            assert!(
                crate::discussion::is_hash_id(&question),
                "v13 {question}, n={n}"
            );
            let alias = |old: &str| -> String {
                conn.query_row(
                    "SELECT new FROM discussion_aliases WHERE ticket = ?1 AND old = ?2",
                    params![open, old],
                    |row| row.get(0),
                )
                .expect("alias")
            };
            assert_eq!(alias("c-000001"), comment, "v13 alias, n={n}");
            assert_eq!(alias("q-000001"), question, "v13 alias, n={n}");
            let suggestion_owner: String = conn
                .query_row("SELECT question FROM suggestions", (), |row| row.get(0))
                .expect("suggestion");
            assert_eq!(suggestion_owner, question, "v13 suggestions follow, n={n}");
            let without_add: i64 = conn
                .query_row(
                    "SELECT (SELECT COUNT(*) FROM comments c WHERE NOT EXISTS (SELECT 1 FROM \
                     discussion_events e WHERE e.entity = c.id AND e.op = 'comment.add')) + \
                     (SELECT COUNT(*) FROM questions q WHERE NOT EXISTS (SELECT 1 FROM \
                     discussion_events e WHERE e.entity = q.id AND e.op = 'question.add'))",
                    (),
                    |row| row.get(0),
                )
                .expect("add events");
            assert_eq!(without_add, 0, "v13 add events, n={n}");
        }
        if n < 25 && seeded {
            // Only levels from 16 on seed a holder (alice).
            let claimed: Option<String> = conn
                .query_row(
                    "SELECT claimed_at FROM tickets WHERE id = ?1",
                    params![open],
                    |row| row.get(0),
                )
                .expect("claimed_at");
            let held = (n >= 16).then_some(MODIFIED);
            assert_eq!(claimed.as_deref(), held, "v25 claimed_at, n={n}");
            let leases: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM tickets WHERE lease_ttl IS NOT NULL OR \
                     lease_expires_at IS NOT NULL",
                    (),
                    |row| row.get(0),
                )
                .expect("leases");
            assert_eq!(leases, 0, "v25 leases, n={n}");
        }
        if (1..13).contains(&n) {
            // v28 (only levels below 13 seed a comment): an existing comment
            // is on the document its `target` names.
            let doc: Option<String> = conn
                .query_row(
                    "SELECT doc FROM comments WHERE target = 'desc'",
                    (),
                    |row| row.get(0),
                )
                .expect("doc");
            assert_eq!(doc, None, "v28 doc, n={n}");
        }
        if n < 18 {
            let unowned: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM fts WHERE rowid NOT IN (SELECT fts_rowid FROM \
                     fts_rows WHERE fts_rows.ticket_id = fts.ticket_id)",
                    (),
                    |row| row.get(0),
                )
                .expect("owners");
            assert_eq!(unowned, 0, "v18 fts_rows backfill, n={n}");
        }
        if n < 13 && seeded {
            // v19 (only levels below 13 seed a question): the legacy
            // question's option `yes` joined its index row.
            assert_eq!(matching(conn, "yes"), [open], "v19 option texts, n={n}");
        }
        if (6..22).contains(&n) {
            let (id, caption): (String, String) = conn
                .query_row("SELECT id, caption FROM assets", (), |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .expect("asset");
            assert!(crate::asset_log::is_hash_id(&id), "v22 {id}, n={n}");
            assert_eq!(caption, "Flubber diagram", "v22 caption, n={n}");
            let alias: String = conn
                .query_row(
                    "SELECT id FROM asset_aliases WHERE alias = 'a-000001'",
                    (),
                    |row| row.get(0),
                )
                .expect("alias");
            assert_eq!(alias, id, "v22 alias, n={n}");
            let ops: String = conn
                .query_row(
                    "SELECT group_concat(op) FROM (SELECT op FROM asset_events \
                     WHERE entity = ?1 ORDER BY at, n)",
                    params![id],
                    |row| row.get(0),
                )
                .expect("events");
            assert_eq!(ops, "asset.add,asset.caption", "v22 events, n={n}");
        }
    }

    /// v27: every existing ticket has the hash of its empty report, so the
    /// migration moves no revision (an empty report is not in it).
    #[test]
    fn the_report_hash_default_is_the_hash_of_an_empty_report() {
        let step = migrations()
            .iter()
            .find(|step| step.version == 27)
            .expect("v27");
        let default = format!("DEFAULT '{}'", crate::hashes::doc_hash(""));
        assert!(step.sql.contains(&default), "{}", step.sql);
    }

    #[test]
    fn the_chain_is_consecutive_and_ends_on_the_storage_version() {
        // The one literal pin: bump it in the same commit as each migration.
        assert_eq!(STORAGE_SCHEMA_VERSION, 28);
        let steps = migrations();
        assert_eq!(
            steps.last().map(|step| step.version),
            Some(STORAGE_SCHEMA_VERSION)
        );
        for (index, step) in steps.iter().enumerate() {
            assert_eq!(step.version as usize, index + 1, "prefix n = version n");
        }
    }

    #[test]
    fn every_prefix_migrates_to_the_fresh_schema_and_keeps_its_data() {
        let mut fresh = conn_at(0);
        migrate(&mut fresh).expect("fresh migrate");
        let reference = schema_dump(&fresh);
        for n in 0..migrations().len() {
            let mut conn = conn_at(n);
            seed(&conn, n);
            let counts = surviving_counts(&conn);
            let before = if n >= 1 { titles(&conn) } else { Vec::new() };

            migrate(&mut conn).unwrap_or_else(|err| panic!("migrate from {n}: {err}"));
            assert_eq!(
                user_version(&conn).expect("version"),
                STORAGE_SCHEMA_VERSION,
                "n={n}"
            );
            // (a) the schema equals a fresh database's.
            assert_eq!(
                schema_dump(&conn),
                reference,
                "schema after migrating from {n}"
            );
            // Survival: every row that existed is still there.
            for (table, rows) in counts {
                assert_eq!(
                    count(&conn, table),
                    rows,
                    "{table} rows after migrating from {n}"
                );
            }
            assert_eq!(titles(&conn), before, "titles after migrating from {n}");
            // (b) each later step's data promise.
            step_promises(&conn, n);
            // (c) the index equals what a rebuild would write.
            let fts = fts::consistency(&conn).expect("consistency");
            assert!(fts.is_consistent(), "FTS after migrating from {n}: {fts:?}");
        }
    }

    /// A pre-release v9 already shipped `mirror_parents` (TCK-0116): the v10
    /// step must be a no-op on it, not a failure.
    #[test]
    fn a_v9_that_already_has_mirror_parents_migrates_as_a_no_op() {
        let mut conn = conn_at(9);
        conn.execute_batch(
            "CREATE TABLE mirror_parents (\n  ticket TEXT PRIMARY KEY,\n  parent TEXT NOT NULL\n);",
        )
        .expect("pre-release table");
        conn.execute(
            "INSERT INTO mirror_parents (ticket, parent) VALUES ('TCK-0001', '')",
            (),
        )
        .expect("baseline row");
        migrate(&mut conn).expect("migrate");
        assert_eq!(
            user_version(&conn).expect("version"),
            STORAGE_SCHEMA_VERSION
        );
        assert_eq!(count(&conn, "mirror_parents"), 1, "existing rows kept");
    }

    #[test]
    fn a_newer_database_is_refused_before_any_ddl() {
        let newer = STORAGE_SCHEMA_VERSION + 1;
        let mut conn = Connection::open_in_memory().expect("open");
        conn.pragma_update(None, "user_version", i64::from(newer))
            .expect("user_version");
        let err = migrate(&mut conn).expect_err("newer database must be refused");
        assert_eq!(err.kind, ErrorKind::Storage);
        let expected = format!(
            "database schema version ({newer}) does not match this build's storage schema \
             version ({STORAGE_SCHEMA_VERSION})"
        );
        assert!(err.message.contains(&expected), "{}", err.message);
        assert!(schema_dump(&conn).is_empty(), "no DDL may run");
        assert_eq!(user_version(&conn).expect("version"), newer);
    }
}
