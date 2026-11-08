---
id: TCK-0016
title: 'Full-text search (FTS5)'
status: done
theme: search
release: 2
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T11:05:00Z
closed: 2026-08-25T11:05:00Z
status_changed: 2026-08-25T11:05:00Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-25T11:05:00Z
revision: a6871c93147beb41
blocks: []
related: []
parent:
---

# Description

`ticket search <query>` over SQLite FTS5 (SPEC §6): title, description, spec,
comments, and questions searchable with scope filters, bm25 ranking, snippets
in the markdown output, deleted excluded.

## Scope

- FTS5 table + app-side maintenance hooks on every write path (no triggers —
  writes already funnel through the store layer).
- Query passthrough with documented FTS5 syntax (phrases, `OR`, prefix `*`,
  column filters) composed with `--scope title|desc|spec|comments|questions|all`.
- Ranked one-row-per-ticket output with `«»`-marked snippets; `--json`.
- `ticket sync --reindex` full-rebuild repair hammer.

## Acceptance

- Every mutation path keeps the index in sync — no stale hits, no manual care.
- `kebab-case`, `snake_case`, and `PRJ-0042` tokens match (tokenizer config).
- Deleted tickets and their comments/questions never match; restore reindexes.
- One row per ticket (best hit), snippet with context and ellipses.
