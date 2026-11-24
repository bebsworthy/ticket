---
id: TCK-8aa8

title: Warn when starting a ticket that still has open blockers

status: done
closed: 2026-11-24T09:53:57Z
status_changed: 2026-11-24T09:53:57Z

theme: core

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-9kq8, TCK-f0k4]

parent:

rank:
---

# Description

## Why

Moving a ticket to `doing` (or claiming it) while a blocker is open is usually a mistake by an agent that didn't read the links. ticket already has an advisory-warning pattern for parents; the same pattern fits blockers.

## Source

ppm-lite IDEA-050 Dependency-Aware Status Guard (`~/wip/ppm-lite/ideas/IDEA-050-dependency-aware-status-guard.md`) — on a status change, check blockers first; offer continue / jump to blocker; decisions logged; bulk mode shows conflict counts. Also IDEA-010 Ready-to-Start Quality Gate.

## Rough implementation in ticket

- On `move doing`, `claim`, `next --claim` and the PATCH equivalent: if open blockers exist, print `warning: TCK-x has N open blockers: …` (stderr; `data.warnings` + a structured twin). Never blocks, exit code unchanged.
- `next` already skips blocked tickets; this covers the direct paths.
- SPA: the move toast carries the warning and an "Open blocker" action.

## Benefits

- **Agent:** an immediate nudge before wasting a session on blocked work.
- **Human:** fewer "why did it start this?" surprises.
