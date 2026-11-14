---
id: TCK-znwp
was: TCK-0030

title: '`ticket similar`'

status: done
closed: 2026-08-26T20:04:37Z
status_changed: 2026-08-26T20:04:37Z

theme: search

release: 4

created: 2026-08-24T18:00:00Z

blocks: [TCK-zwrb]

related: []

parent:

rank:
---

# Description

The similarity query (SPEC §6, Q-021): `ticket similar <ID>` embeds the ticket's
chunks (already indexed by TCK-zg3w), cosine-scores every other ticket (max over
its chunks), and prints a top-k ranked list with scores and shared-theme notes.
API twin `GET /api/tasks/:id/similar` for a future UI affordance.

## Scope

- Query pipeline: embed target's chunks → brute-force cosine over the index →
  per-ticket max score → top-k (default 10, `--limit`).
- Output: ranked table (score bar, id, title, shared theme/release markers);
  `--json`.
- Guardrails: excluded self; deleted excluded; stale-index warning when target
  or others changed since last embed.

## Acceptance

- Semantically related fixture (tickets about "mirror sync") ranks above
  unrelated ones; exact-duplicate description scores ~1.0 top.
- `--limit` respected; hidden from help when built without the feature;
  without an index: actionable error (`ticket index build`).
- Stale index (edits after last build) → warning line, results still returned.
