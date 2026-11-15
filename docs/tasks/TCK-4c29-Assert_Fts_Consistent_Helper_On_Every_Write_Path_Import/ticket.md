---
id: TCK-4c29

title: 'assert_fts_consistent helper on every write path (import, adopt, sync, replay, kill points)'

status: backlog
closed:
status_changed: 2026-11-15T11:35:23Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank: 6094848
---

# Description

## Problem
FTS consistency (index == rebuild) is checked thoroughly only for store write paths (`tests/fts_store.rs index_rows_match…`, `rebuild_fts_is_equivalent…`). Import, adoption (TCK-stcf `fts_rows`), discussion replay, `sync --keep-file`, fresh-db rebuild and kill-point healing only get spot `search_fts` checks (`import.rs:774,968`). AGENTS.md calls out that raw writes silently bypass FTS — exactly the class this would catch.

## Fix
`tests/common`: `assert_fts_consistent(&Store)` — dump the FTS content table, rebuild into a scratch copy, compare row sets (and `fts_rows` map). Call it at the end of every test in `sync.rs`, `import.rs`, `discussion_sync.rs`, `kill_points.rs`, `fresh_db.rs`, `shared_state_sync.rs`, `mirror.rs`.

## Acceptance
- Helper exists and is called in the listed suites.
- Deliberately breaking FTS maintenance in one import path makes a test fail.
