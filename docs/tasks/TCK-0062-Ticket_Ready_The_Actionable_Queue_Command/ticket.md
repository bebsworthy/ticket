---
id: TCK-0062
title: 'ticket ready — the actionable-queue command'
status: idea
theme: cli
release:
created: 2026-08-28T09:14:53Z
modified: 2026-10-29T21:20:14Z
closed:
status_changed: 2026-10-29T21:20:14Z
history:
- backlog@2026-08-28T09:14:53Z
- idea@2026-10-29T21:20:14Z
revision: b1088cb2694e781d
blocks: []
related: [TCK-0116]
parent:
---

# Description

CLI twin of the web ready view (TCK-0056): `ticket ready` lists actionable tickets (open ∧ unblocked ∧ no unresolved questions, priority order); `--explain` says what blocks each deferred one; `--json` for agents. The single most convergent primitive in the agent-tracker landscape (beads `bd ready --explain`, task-master `next`, trekker, PlanDB — SYNTHESIS #15).

No schema change; adds a verb without touching the frozen CLI tree (goldens still govern output).
