---
id: TCK-0056
title: Ready-queue view and blocked-by tooltips on the board
status: backlog
theme: web-ui
release:
priority: high
created: 2026-08-28T09:14:37Z
modified: 2026-08-28T09:14:38Z
closed:
revision: c4aa6a55d629815e
blocks: []
related: [TCK-0062]
---

# Description

No surface answers "what can start now" although blocks links and cycle-checked traversal exist in the store (audit F10; SYNTHESIS J4). The same bet every agent-tracker makes (beads `bd ready --explain`, task-master `next`, PlanDB readiness views): the queue is the product.

**Add**: a Ready toggle/filter on the board (open ∧ unblocked, priority order); "blocked by KITE-xxxx" tooltip on cards carrying blocks links; compact dependency strip in RelationsPanel. CLI twin tracked separately (`ticket ready`).
