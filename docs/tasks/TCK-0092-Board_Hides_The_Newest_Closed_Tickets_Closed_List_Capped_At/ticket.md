---
id: TCK-0092
title: 'Board hides the newest closed tickets — closed list capped at 50 by id, not by closed_at'
status: done
theme: web-ui
release:
created: 2026-10-22T19:21:51Z
modified: 2026-10-22T19:49:54Z
closed: 2026-10-22T19:49:54Z
status_changed: 2026-10-22T19:49:54Z
history:
- todo@2026-10-22T19:21:51Z
- done@2026-10-22T19:49:54Z
revision: b40982465d1ef60e
blocks: []
related: []
parent:
---

# Description

The board's closed section silently drops the most recently closed tickets. `GET /api/tasks?status=closed` orders by `num` with the default `LIMIT 50` (`crates/ticket/src/store/tickets.rs` list path, `ORDER BY num`); the SPA then sorts closed columns by `closed_at` desc — but only within the 50 *oldest* tickets. On TCK today (78 closed), TCK-0052…TCK-0090 never appear on the board.

The truncation hint "showing 50 of 78 — narrow the filters" (`spa/src/routes/Board.svelte` closed-truncation) is misleading: no filter is involved, and the hidden rows are the most relevant ones.

## Expected

- A `status=closed` list orders by `closed_at` desc server-side (matching SPEC §7's closed-column order, q-000019), so the cap keeps the newest.
- The closed section offers a "show more" (paged) instead of telling the user to narrow filters.

## Repro

`ticket serve` on a project with >50 closed tickets → expand "closed" → the newest closed ticket is missing.
