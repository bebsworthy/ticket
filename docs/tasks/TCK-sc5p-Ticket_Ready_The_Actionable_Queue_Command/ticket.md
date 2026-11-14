---
id: TCK-sc5p
was: TCK-0062

title: 'ticket ready — the actionable-queue command'

status: idea
closed:
status_changed: 2026-10-29T21:20:14Z

theme: cli

release:

created: 2026-08-28T09:14:53Z

blocks: []

related: [TCK-3caf]

parent:

rank: 5373952
---

# Description

CLI twin of the web ready view (TCK-p3gf): `ticket ready` lists actionable tickets (open ∧ unblocked ∧ no unresolved questions, priority order); `--explain` says what blocks each deferred one; `--json` for agents. The single most convergent primitive in the agent-tracker landscape (beads `bd ready --explain`, task-master `next`, trekker, PlanDB — SYNTHESIS #15).

No schema change; adds a verb without touching the frozen CLI tree (goldens still govern output).
