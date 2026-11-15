---
id: TCK-zx2w

title: Schema migration matrix and newer-database refusal test

status: backlog
closed:
status_changed: 2026-11-15T11:35:23Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank: 6029312
---

# Description

## Problem
`crates/ticket/src/store/schema.rs` (531 lines) has 0 unit tests. The only "upgrade" tests fake an old database by dropping columns from a current one (`tests/fts_store.rs:176-191` v1, `tests/status_changed.rs:~415` v7, `tests/store.rs:169-193` v9). The DROP lists must be hand-edited per migration and never build v13–v18 from a genuinely older state. The refusal of a database whose `user_version` is newer than the build (`schema.rs:509-517`) is untested. Schema `18` is hard-coded in ~10 test places (`store.rs:108,142,191,380`, `fts_store.rs:125,198,217`, `status_changed.rs:435`, `project.rs:722`, `discussion_sync.rs:863`); `fts_store.rs:123 fresh_database_is_schema_v9…` name is stale.

## Fix
In-source test (`migrations()` is `pub(crate)`): for every N in 0..len, apply `migrations()[..N]` to a fresh DB, seed representative rows valid at that version, run the remaining migrations, then assert (a) `sqlite_master` DDL equals a fresh DB's, (b) seeded data survived/was transformed as each migration promises, (c) FTS rebuild equals the live index. New migrations are covered automatically. Add the newer-version refusal test. Replace hard-coded `18` with `STORAGE_SCHEMA_VERSION` (keep one explicit pin).

## Acceptance
- Adding migration 19 without touching the matrix still runs it from every prior version.
- Newer-DB refusal tested (error kind + message).
- No literal schema number in tests except one pin.
