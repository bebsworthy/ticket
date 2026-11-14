---
id: TCK-pbqq
was: TCK-0007

title: Links between tickets

status: done
closed: 2026-08-24T21:20:44Z
status_changed: 2026-08-24T21:20:44Z

theme: cli

release: 1

created: 2026-08-24T18:00:00Z

blocks: []

related: []

parent:

rank:
---

# Description

Relations between tickets per SPEC §4.4: `blocks` stored once (inverse `blocked_by`
derived), `related` symmetric stored under the lower ID, cycles permitted but warned,
plus the CLI: `link add|remove <kind> <OTHER-ID>` and `links` view.

## Scope

- `link add blocks|blocked-by|related <OTHER-ID>` — `blocked-by` is sugar that
  inserts the reversed `blocks` edge.
- `link remove <kind> <OTHER-ID>`; `task <ID> links` render.
- Cycle detection (DFS) → warning line in mutation output, never an error.
- Show/list surfacing: `blocks:`/`blocked-by:`/`related:` lines (TCK-4ab4 contract).

## Acceptance

- Adding A blocks B then querying B shows `blocked-by: A` — one row, two views.
- Self-link and duplicate link → errors; cross-project ID → error.
- Link ops don't change document hashes (TCK-s7y9 invariance holds).
- Cycle A→B→C→A: allowed, warned once in output, no infinite loop in `links`.
