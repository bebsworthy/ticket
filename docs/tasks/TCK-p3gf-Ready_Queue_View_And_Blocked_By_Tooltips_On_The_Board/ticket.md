---
id: TCK-p3gf
was: TCK-0056

title: Ready-queue view and blocked-by tooltips on the board

status: done
closed: 2026-11-24T12:11:14Z
status_changed: 2026-11-24T12:11:14Z

theme: web-ui

release:

created: 2026-08-28T09:14:37Z

blocks: []

related: [TCK-3caf, TCK-a1hx, TCK-f0k4, TCK-yj16]

parent:

rank:
---

# Description

No surface answers "what can start now" although blocks links and cycle-checked traversal exist in the store (audit F10; SYNTHESIS J4). The same bet every agent-tracker makes (beads `bd ready --explain`, task-master `next`, PlanDB readiness views): the queue is the product.

**Add**: a Ready toggle/filter on the board (open ∧ unblocked, priority order); "blocked by KITE-xxxx" tooltip on cards carrying blocks links; compact dependency strip in RelationsPanel. CLI twin tracked separately (`ticket ready`).
