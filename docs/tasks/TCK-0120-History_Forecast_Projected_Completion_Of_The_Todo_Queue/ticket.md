---
id: TCK-0120
title: 'History forecast: projected completion of the todo queue'
status: done
theme: core
release:
created: 2026-11-08T12:19:49Z
modified: 2026-11-08T14:39:37Z
closed: 2026-11-08T14:39:37Z
status_changed: 2026-11-08T14:39:37Z
history:
- todo@2026-11-08T12:19:49Z
- doing@2026-11-08T14:32:39Z
- done@2026-11-08T14:39:37Z
revision: 3e7070b9a0beb7d2
blocks: []
related: [TCK-0118]
parent:
---

# Description

An optional **forecast** row pinned to the top of the History gantt (TCK-0119), projecting when the current todo queue will be done.

## Approach: throughput, not summed doing time

Summing average doing time over N todo tickets assumes serial, gap-free work and gives badly optimistic dates — work here is bursty and parallel, with idle days between. Use **throughput** (tickets reaching done per calendar day), which already prices in parallelism, idle days and wait time.

- **Monte Carlo**: take daily done counts over a trailing window (~30 days, zero days included), simulate a few thousand futures by sampling days until the todo count is exhausted, and read the **p50** and **p85** end dates.
- Render as a single bar from now: solid to p50, faded to p85. The row label carries the numbers, e.g. `14 todo · 2.3/day · p50 Nov 15 · p85 Nov 21`.
- Toolbar toggle, **off by default**, URL-synced like the other History filters.
- Pure client-side function in `spa/src/lib/history.ts` over the existing `/api/history` payload — no API change; unit-tested with a seeded RNG for determinism.

## Rules

- Throughput sample uses the **whole project's** done history; the todo count follows the **current filters** (so a tag filter doesn't starve the sample).
- Exclude canceled tickets, and parent tickets that have children (they close with their children and would double-count).
- Too little history (no completions in the window) → the row shows "not enough history" instead of a date.

## Later (not v1)

- **Ghost bars**: each todo row gets a dashed bar ending at its own p50 date (k-th in queue order — board order / priority), using the future buffer; tickets in doing get a dashed tail of max(median doing − elapsed, floor).
- Respect `blocked_by`: a ghost bar can't start before its blocker's projected end.

## Done when

The forecast row toggles via toolbar and URL; numbers match a unit-tested reference; Playwright covers the toggle; SPEC/CHANGELOG updated.

## As built

- The queue is **todo + doing** (doing tickets still consume throughput); the label reads `N to go · rate`.
- Throughput buckets are trailing 24-hour days ending now (no partial-day bias), seeded Mulberry32 so the dates don't jitter on the minute tick.
- The rate shows `/wk` under one a day (`0.2/wk`, not `0.0/day`).
- Empty queue → `clear`; no done close in the window → "Not enough history".
- The row is sticky under the axis; the track extends so p85 stays in view; the summary line adds both dates.
