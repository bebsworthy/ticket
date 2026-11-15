---
id: TCK-se8t

title: Watcher intermittently misses a pulled HEAD move + new ticket dir under load

status: backlog
closed:
status_changed: 2026-11-15T20:52:21Z

theme: mirror-sync

release:

created: 2026-11-15T20:52:21Z

blocks: []

related: [TCK-96sw]

parent:

rank: 5898240
---

# Description

## Problem
`sse::git::a_pulled_head_move_and_new_directory_announce_a_task_event` (in `crates/ticket/tests/api/sse/git.rs`) intermittently gets no `task` frame at all within 10 s.

Rates measured during TCK-96sw:
- 4 of 400 sse suite runs under CPU and IO load
- 0 of 160 isolated runs
- 1 of 160 on the pre-96sw suite, so it predates that ticket

Five write-order windows were probed, each with a deliberate 700 ms pause: a half-written directory, a missing `history.log`, a truncated ref, and HEAD moved first. All of them passed. So this looks like an event the watcher or mirror probe misses under load, not a timing margin in the test. A user who pulls while `ticket serve` runs could miss a live board update.

## Investigate
- `server/events.rs`: the watcher scan, `WATCH_MAX_DEFER` (TCK-fgq3), and the HEAD-move check path.
- Is a pulled HEAD move plus a new ticket directory ever coalesced into a check that sees nothing new? For example, `mirror_state` already updated by a concurrent CLI, or a scan deferred past the change and then skipped.
- Reproduce with the stress harness from TCK-96sw (4 parallel suite copies plus CPU/IO hogs).

## Acceptance
- Root cause identified.
- The test passes 400/400 under the same load.
- Or: a product fix with a regression test that fails without it.
