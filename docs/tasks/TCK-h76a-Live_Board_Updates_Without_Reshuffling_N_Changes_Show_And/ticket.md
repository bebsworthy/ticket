---
id: TCK-h76a

title: 'Live board updates without reshuffling — "N changes, show" and pause'

status: idea
closed:
status_changed: 2026-11-14T21:45:53Z

theme: web-ui

release:

created: 2026-11-14T21:45:53Z

blocks: []

related: []

parent:

rank: 6271795
---

# Description

## Why

With several agents writing, the board refetches and cards jump while the human is reading or about to drag. A gentle arrival banner and a pause switch keep the board stable when the human wants it.

## Source

ppm-lite realtime UX `~/wip/ppm-lite/apps/web/src/features/realtime/` (pause/resume toggle, "N new items — Show / Dismiss" banner, transient row highlights in `use-row-highlights.ts`); research `~/wip/ppm-lite/docs/research/ux/ux-issue-list-workspace.md` (don't auto-insert rows; 200–400ms flash on update; "last updated Ns ago"); IDEA-014 Live Query Change Feed.

## Rough implementation in ticket

- SPA only: SSE refetches still run, but while paused (or while a drag/editor is active) the new list is held and a banner says `3 changes — Show`.
- Changed cards flash briefly when applied; a pause toggle in the board toolbar, remembered per project.
- No API change — the existing SSE events carry enough.

## Benefits

- **Human:** a calm board during review even while agents work.
- **Agent:** none directly; makes the human side of the loop usable at higher agent throughput.
