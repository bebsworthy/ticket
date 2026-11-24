---
id: TCK-adk5

title: 'Bulk changes from the CLI — many ids or a query, dry-run, per-item results'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: cli

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-hwx5, TCK-y4x8, TCK-yj16]

parent:

rank: 6298009
---

# Description

## Why

Agents routinely need "move these 12 to backlog", "set release 3 on everything in theme X", "re-parent these". Today that's one command per ticket, and a mid-way failure leaves an unclear state. The SPA has multi-select (TCK-y4x8), the CLI and API don't.

## Source

ppm-lite bulk engine: `POST nodes:batch` in `~/wip/ppm-lite/apps/api/src/domain/graph/domain-graph.service.ts` (atomic or partial mode, per-op `expectedVersion`, set/add/remove modes, filter-based batch by query text with a cap); research `~/wip/ppm-lite/docs/research/benchmarks/benchmark-type-aware-bulk-editing.md` (per-item result summary, undo window over confirmation, "applies to N of M"); IDEA-016, IDEA-017, IDEA-041.

## Rough implementation in ticket

- `ticket update --ids A,B,C` (or ids on stdin, or `--query` once the query language exists) with the same JSON patch as `task <ID> update`.
- `--dry-run` prints what would change per ticket; the real run prints `updated N of M` plus each failure with its reason; `expect_revision` per id is optional.
- Partial by default; `--atomic` for all-or-nothing in one transaction.
- API twin for the SPA's bulk bar so it stops issuing one request per card.

## Benefits

- **Agent:** grooming and re-planning in one verifiable call.
- **Human:** safe large edits with a preview, from the CLI or the board.
