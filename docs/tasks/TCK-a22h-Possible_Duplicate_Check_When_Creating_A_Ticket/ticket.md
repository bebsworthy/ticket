---
id: TCK-a22h

title: Possible-duplicate check when creating a ticket

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: search

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-1qaa, TCK-218a]

parent:

rank: 5406720
---

# Description

## Why

Agents (and humans in a hurry) file tickets that already exist, especially across sessions where the earlier ticket isn't in context. ticket already has FTS and an optional embeddings "similar" engine, but they're only consulted on demand.

## Source

ppm-lite IDEA-005 Duplicate Issue Guardrails (`~/wip/ppm-lite/ideas/IDEA-005-duplicate-issue-guardrails.md`) — likely duplicates shown while typing a title, advisory not blocking; IDEA-101 Duplicate Merge Workbench (compare two, keep one, move links/comments, close the other as duplicate).

## Rough implementation in ticket

- `task new` runs the existing similar core (embeddings when built, else FTS title match) over open tickets and prints `note: possible duplicates: TCK-xxxx — title, …` to stderr; `--json` adds `data.possible_duplicates`. Never blocks, never changes the exit code.
- The SPA composer shows the same list under the title field as you type (debounced `/api/tasks/{id}/similar`-like endpoint over a draft title).
- Later: a "merge into…" action that moves links/comments and cancels the duplicate with a `related` link.

## Benefits

- **Agent:** sees the existing ticket immediately after creating and can cancel/link instead of drifting into parallel work. Complements idempotent create (TCK-218a), which only stops exact retries.
- **Human:** a cleaner backlog without manual dedup passes.
