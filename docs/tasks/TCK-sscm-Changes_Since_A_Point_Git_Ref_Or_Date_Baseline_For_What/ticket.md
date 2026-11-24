---
id: TCK-sscm

title: 'Changes since a point — git-ref or date baseline for "what happened while I was away"'

status: done
closed: 2026-11-24T13:13:11Z
status_changed: 2026-11-24T13:13:11Z

theme: core

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-2h35, TCK-9trw, TCK-tawn]

parent:

rank:
---

# Description

## Why

The human's main loop is: leave agents working, come back, find out what happened. The board shows current state, not deltas. ppm-lite tried snapshots but stored only the query, not the data, so they couldn't answer this. ticket has a better baseline for free: the mirror is in git.

## Source

ppm-lite IDEA-018 Realtime Catch-Up Digest, IDEA-004 Snapshot Delta Brief, IDEA-013 Snapshot Baseline Compare, IDEA-056 View Membership Change Reasons (`~/wip/ppm-lite/ideas/`); the snapshot shortfall in `apps/web/src/features/reports/hooks/use-report-shell.ts`.

## Rough implementation in ticket

- `ticket changes --since <git-ref|date|last>`: read the mirror at the ref (git show of `ticket.md` files) or use status_history / comment / question timestamps for a date; report created, closed, moved (from → to), retitled, new questions, answered questions, new comments — grouped, newest first.
- `--since last` keeps a per-checkout "last viewed" stamp (DB only).
- SPA: a "Since your last visit" panel on the board/history page, using the same core; pairs with the activity feed and unread dots in TCK-9trw, which covers persistence of events.

## Benefits

- **Human:** a one-screen catch-up after a session of agent work; easy review of what to check.
- **Agent:** a session-start primer — "what changed since my last commit" — without reading every ticket.
