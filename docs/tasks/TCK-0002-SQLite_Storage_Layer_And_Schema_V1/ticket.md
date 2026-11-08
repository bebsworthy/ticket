---
id: TCK-0002
title: SQLite storage layer and schema v1
status: done
theme: storage
release: 1
created: 2026-08-24T18:00:00Z
modified: 2026-08-27T12:35:11Z
closed: 2026-08-27T12:35:11Z
status_changed: 2026-08-27T12:35:11Z
history:
- todo@2026-08-24T18:00:00Z
- done@2026-08-27T12:35:11Z
revision: 14e166a7656bc6a7
blocks: [TCK-0003, TCK-0004]
related: []
parent:
---

# Description

The embedded database foundation: rusqlite (bundled SQLite with FTS5), schema v1 DDL
for every entity in SPEC §4, a forward-only migration runner keyed on
`PRAGMA user_version`, WAL + busy-timeout connection management, and typed row
mapping. All later tickets write through this layer — no SQL outside `src/store/`.

## Scope

- Connection helper: open `<project>/.ticket/ticket.db` with WAL, foreign_keys,
  busy_timeout 5s; single writer at a time per process.
- Schema v1: tickets, comments, questions, suggestions, blocks, related, themes,
  counters, mirror_state (SPEC §5.1/§5.2.1).
- Migration runner + schema version constant shared with `ticket version`.
- Seed: counter row, default themes (`core`, `storage`, `cli`, … from backlog README).

## Acceptance

- Fresh open creates schema idempotently; `user_version` = 1.
- Re-opening an existing DB never mutates beyond pending migrations.
- Store-layer unit tests run against tempdir DBs, no global state.
- WAL files live in `.ticket/` and never leak temp journals into `task_dir`.
