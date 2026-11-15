---
id: TCK-f0k4

title: Blocker root-cause trace and critical path

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: web-ui

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-8aa8, TCK-p3gf, TCK-sc5p, TCK-yj16]

parent:

rank: 6127616
---

# Description

## Why

When a ticket is blocked through a chain, what the human needs is the furthest unresolved blocker — the one to actually work on. The detail page already shows the transitive chain line, but doesn't name the root or show which chain is longest.

## Source

ppm-lite IDEA-052 Blocker Root-Cause Trace (one click to the furthest unresolved upstream blocker, as a step list), IDEA-092 Timeline Critical Path Overlay, IDEA-003 Dependency Pressure Board (items blocking many others highlighted), IDEA-057 Inline Dependency Context Popover — `~/wip/ppm-lite/ideas/`.

## Rough implementation in ticket

- Core: for a ticket, walk open `blocked_by` edges to the open tickets with no open blockers (roots); for the project, rank open tickets by how many open tickets they transitively unblock.
- CLI: `task <ID>` shows `root blockers: …`; `ticket ready` (TCK-sc5p) can sort by "unblocks most".
- SPA: a "Root blockers" line in the relations panel; a board badge "unblocks N" on high-leverage cards; optional critical-path highlight on the plan view.

## Benefits

- **Agent:** picks the work that unblocks the most; explains why something can't start.
- **Human:** sees where the backlog is actually stuck.
