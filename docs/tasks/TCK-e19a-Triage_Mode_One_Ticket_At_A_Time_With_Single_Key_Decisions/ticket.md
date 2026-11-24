---
id: TCK-e19a

title: 'Triage mode — one ticket at a time with single-key decisions'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: web-ui

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-ft9h, TCK-msnp]

parent:

rank: 6193152
---

# Description

## Why

Idea and backlog columns grow faster than they're reviewed, especially when agents file ideas. Walking a board card by card mixes navigation and decision. A focused one-at-a-time mode makes triage a short, finishable session.

## Source

ppm-lite design handoff `~/wip/ppm-lite/designs/claudedesign-prioritization/project/prioritize/view-triage.jsx` (one item, progress "n of N triaged", digit keys assign, `s` skip, ⌘Z undo, 50-step history); IDEA-001 Guided Triage Inbox and IDEA-086 Sequential Review Mode in `~/wip/ppm-lite/ideas/`.

## Rough implementation in ticket

- A `/:code/triage?status=idea` route (or a mode of the peek): shows the full ticket (description, spec summary, similar tickets), keys move it — e.g. `t` todo, `b` backlog, `x` cancel, `s` skip, a theme picker key, `p` set parent — with the existing undo toast.
- Scope from the board filters or a query; progress bar; ends with a summary of what moved.
- CLI equivalent is optional (`ticket triage` interactive prompt) — agents don't need it.

## Benefits

- **Human:** clears an idea pile in one sitting without losing place; decisions are fast and reversible.
- **Agent:** gets a groomed backlog — fewer stale ideas competing in `next`.
