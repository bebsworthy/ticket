---
id: TCK-0056
title: Ready-queue view and blocked-by tooltips on the board
status: idea
theme: web-ui
release:
created: 2026-08-28T09:14:37Z
modified: 2026-10-29T21:20:11Z
closed:
status_changed: 2026-10-29T21:20:11Z
history:
- backlog@2026-08-28T09:14:37Z
- idea@2026-10-29T21:20:11Z
revision: 969e2e37fbb46a6b
blocks: []
related: [TCK-0116]
parent:
---

# Description

No surface answers "what can start now" although blocks links and cycle-checked traversal exist in the store (audit F10; SYNTHESIS J4). The same bet every agent-tracker makes (beads `bd ready --explain`, task-master `next`, PlanDB readiness views): the queue is the product.

**Add**: a Ready toggle/filter on the board (open ∧ unblocked, priority order); "blocked by KITE-xxxx" tooltip on cards carrying blocks links; compact dependency strip in RelationsPanel. CLI twin tracked separately (`ticket ready`).
