---
id: TCK-p727

title: 'Human-only fence — keep a ticket out of next, ready and plan'

status: canceled
closed: 2026-11-24T04:23:53Z
status_changed: 2026-11-24T04:23:53Z

theme: core

release:

created: 2026-11-14T17:56:54Z

blocks: []

related: [TCK-y6yk]

parent:

rank:
---

# Description

A flag (e.g. `{"human": true}` via update, toggle on the detail page) that excludes a ticket from `next`, `ready` and `plan` streams, so agents never pick it up. Visible marker on the card. Covers most of TCK-y6yk without a new link kind.

Evidence: Kanzo's Human flag / agent-proof Backlog column (research/reports/SYNTHESIS.md §7 #5).

## Closed in the backlog review, 2026-11-24
Covered: `ticket next` skips a ticket that is assigned, and `claim` refuses it, so assigning a ticket to yourself keeps agents off it.
