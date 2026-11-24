---
id: TCK-1ps3

title: 'Board signals — WIP limit, aging thresholds, theme swimlanes (reopens decisions)'

status: canceled
closed: 2026-11-24T04:23:53Z
status_changed: 2026-11-24T04:23:53Z

theme: web-ui

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: []

parent:

rank:
---

# Description

## Why

These are cheap, widely used board aids. Two of them reverse recorded decisions (SPEC §7: "No WIP limits"; theme swimlanes "not built"), so this is filed to revisit them deliberately rather than to build by default. With several agents working, a soft `doing` limit and "stuck for 5 days" signal may now earn their place.

## Source

ppm-lite kanban plugin `~/wip/ppm-lite/apps/web/src/features/reports/components/kanban-plugin/` (`wip-threshold.ts`: muted <80%, amber ≥80%, red over), research `~/wip/ppm-lite/docs/research/benchmarks/benchmark-kanban-board.md` and `ux/ux-kanban-board.md` (advisory limits everywhere, count/limit in the header, swimlanes by a second field); IDEA-024 WIP Limit Indicators, IDEA-077 Issue Aging SLA Badges.

## Rough implementation in ticket

- Optional per-status limit in `.ticket/config.toml`; the lane header shows `3/5` coloured by threshold; never blocks a drop.
- Aging: the card age (already time-in-status) turns amber/red past configurable thresholds per status.
- Swimlanes: one row per theme across lanes, as an alternate grouping lens.

## Benefits

- **Human:** sees overload and stuck work at a glance.
- **Agent:** `next` could respect the doing limit; a stuck-ticket list is a good session-start check.

## Closed in the backlog review, 2026-11-24
Conflicts with SPEC §7 (no WIP limits, swimlanes not built), and cards already show their time in the current status.
