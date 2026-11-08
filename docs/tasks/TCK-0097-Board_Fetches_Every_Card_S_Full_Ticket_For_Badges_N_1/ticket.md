---
id: TCK-0097
title: 'Board fetches every card''s full ticket for badges — N+1 requests per load'
status: done
theme: web-ui
release:
created: 2026-10-22T19:21:58Z
modified: 2026-10-22T20:17:29Z
closed: 2026-10-22T20:17:29Z
status_changed: 2026-10-22T20:17:29Z
history:
- todo@2026-10-22T19:21:58Z
- done@2026-10-22T20:17:29Z
revision: d012913e6abbdc4c
blocks: []
related: [TCK-0093]
parent:
---

# Description

Every board card issues its own `GET /api/tasks/{id}` (`spa/src/components/TicketCard.svelte`, `useQuery(.../api/badges/{id}, taskShow)`) just to read `open_questions` and `links.blocked_by` for its two badges. On TCK that's 78 requests per board load, each carrying the full description + spec bodies. Badges pop in after the cards render, and SSE refetch storms scale with card count.

## Expected

- The list rows (`/api/tasks?status=…`) carry the badge inputs: `open_questions` count and an open-blocker count (which also fixes the blocked-badge bug's semantics in one place).
- Cards render badges from the row; no per-card fetch.
- Perf leg: a board load is O(1) requests regardless of card count.
