---
id: TCK-0021
title: SSE change feed
status: done
theme: web-ui
release: 3
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T20:12:57Z
closed: 2026-08-25T20:12:57Z
status_changed: 2026-08-25T20:12:57Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-25T20:12:57Z
revision: bbfae5b6722b8fd3
blocks: []
related: []
parent:
---

# Description

Live updates for the SPA (SPEC §7, Q-028): an SSE endpoint streaming change
events so Kanban/editors/Q&A reflect CLI activity (the agent working in the
terminal) without refresh. Two write sources exist — the server itself
(broadcast directly) and other processes (CLI) — detected via SQLite
`PRAGMA data_version` polling. Auto-refresh fallback if `EventSource` fails.

## Scope

- `GET /api/events` (SSE, per project): event types `task`, `comment`,
  `question`, `theme`, `link`, `sync` with `{id, rev}` payloads.
- In-process broadcaster (tokio broadcast) fed by store-layer emit hook.
- Cross-process detection: per-connection poller on `data_version` +
  `tickets.max(modified_at)` reconciliation.
- Client fallback: reconnect + full refetch; `Last-Event-ID` resume.

## Acceptance

- CLI `task move` while a board is open → card moves within ~1 s.
- Two browsers + one CLI: all converge; no missed events over 100 rapid writes
  (client refetches on gap via `rev` comparison).
- Server shutdown drops connections cleanly; client auto-refresh path works
  when SSE is unavailable (tested by feature-flagging EventSource off).
