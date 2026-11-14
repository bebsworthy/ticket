# Spec — SQLite storage layer and schema v1

Reference: SPEC §4 (data model), §5.1 (`.ticket/`), §10 (concurrency).

## Crate setup

`rusqlite` with features `["bundled"]`; bundled SQLite must be built with FTS5
(verify the bundled build enables it; if not, vendor compile flags via
`build.rs` — `SQLITE_ENABLE_FTS5`, `SQLITE_ENABLE_JSON1`). Wrap in `Store::open(path)`
returning a long-lived connection; all mutations inside `BEGIN IMMEDIATE` transactions
so ID allocation is race-free across processes (SPEC §10).

## Schema v1 DDL

```sql
CREATE TABLE tickets (
  id TEXT PRIMARY KEY,             -- 'TCK-0x6j'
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
  path TEXT PRIMARY KEY,           -- relative to project root, e.g. 'docs/tasks/TCK-0x6j-…/ticket.md'
  hash TEXT NOT NULL,              -- sha256 hex of last generated content
  generated_at TEXT NOT NULL,
  ticket_revision TEXT NOT NULL    -- ticket.revision when generated
);
```

## Migrations

`migrate(conn)`: read `user_version`; apply ordered `&[Migration { version, sql, post_fn }]`;
bump within one transaction per step. Never rewrite old migrations; additive changes
only (SPEC: never delete data — no destructive migrations, `ALTER … DROP` forbidden).

## Concurrency notes

- WAL + `busy_timeout=5000` covers CLI/server coexistence (SPEC §2 stance 2).
- One connection per process; server may use a small pool but serializes writes
  through a mutex to keep `BEGIN IMMEDIATE` honest.
- Timestamps: `chrono` or `time` — UTC, `format("%Y-%m-%dT%H:%M:%SZ")` everywhere
  (SPEC §4.1). One clock helper, no ad-hoc formatting.

## Tests

- Idempotent open (double-open same DB), migration from empty file, version bump.
- FK enforcement on links/themes; CHECK constraints reject bad status values.
- Concurrent writer test: two processes allocating IDs → no duplicates (spawn via
  threads with separate connections + `BEGIN IMMEDIATE`).
