---
id: TCK-0112
title: 'List view grouped by status, with a split-view peek'
status: backlog
theme: web-ui
release:
created: 2026-10-29T21:57:33Z
modified: 2026-10-29T21:57:39Z
closed:
status_changed: 2026-10-29T21:57:33Z
revision: f3b6d3ffce0ed440
blocks: []
related: [TCK-0098]
---

# Description

A dense list view, an alternative to the kanban, modelled on Linear's list grouped by status.

- A Board/List toggle on the board page. Same filters (search, theme, release, grouping) and same data (`buildBoard`). Persist the chosen view per project.
- One row per ticket: id · status dot · full-width title · theme chip · question/blocked badges · age.
- Rows are grouped under collapsible status headers with counts. done/canceled sit at the bottom, collapsed by default.
- j/k move between rows. Space/Enter opens the peek panel on the right (split view). Change status from the row's kebab or the `s` key.
- Out of scope for v1: drag-to-reorder within the list.

## Done when
- The list renders every open lane and the closed groups.
- Keyboard navigation and peek work.
- Filters are shared with the board.
- Playwright covered; initial-JS budget still ≤ 300 KB gzip.
