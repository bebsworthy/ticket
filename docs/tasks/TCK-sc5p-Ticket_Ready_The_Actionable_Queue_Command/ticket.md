---
id: TCK-sc5p
was: TCK-0062

title: 'ticket ready — the actionable-queue command'

status: backlog
closed:
status_changed: 2026-11-14T17:56:55Z

theme: cli

release:

created: 2026-08-28T09:14:53Z

blocks: []

related: [TCK-3caf, TCK-6whs, TCK-f0k4, TCK-yj16]

parent:

rank: 4849664
---

# Description

CLI twin of the web ready view (TCK-p3gf): `ticket ready` lists actionable tickets (open ∧ unblocked ∧ no unresolved questions, priority order); `--explain` says what blocks each deferred one; `--json` for agents. The single most convergent primitive in the agent-tracker landscape (beads `bd ready --explain`, task-master `next`, trekker, PlanDB — SYNTHESIS #15).

No schema change; adds a verb without touching the frozen CLI tree (goldens still govern output).


## Refresh 2026-11-14 (research/reports/SYNTHESIS.md §7 #1)
- ONE readiness function shared by `next`, the board blocked badge, `plan` and `ready` (Backlog.md v1.51 unified theirs after drift).
- "All blockers done" (AND) semantics; unassigned or lease-expired (see the claim-lease ticket).
- Test checklist from PlanDB's self-filed bugs (#16–18): blocks edges must gate readiness, readiness must be race-free under concurrent claims, children inherit ancestor blockers.
- The web half (TCK-p3gf) rides the same function.
