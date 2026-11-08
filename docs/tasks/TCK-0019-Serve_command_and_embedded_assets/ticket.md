---
id: TCK-0019
title: '`serve` command and embedded assets'
status: done
theme: web-ui
release: 3
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T16:51:46Z
closed: 2026-08-25T16:51:46Z
status_changed: 2026-08-25T16:51:46Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-25T16:51:46Z
revision: e0c7d57fba7c4289
blocks: [TCK-0020]
related: []
parent:
---

# Description

`ticket serve [--port N] [--no-open]`: the axum server hosting the JSON API (M3
tickets build on it) and the embedded SPA, binding `127.0.0.1` only, no auth (SPEC
§7). This ticket delivers the process skeleton: routing table with `/api/*` stubs,
static asset serving from rust-embed with SPA fallback, browser-open convenience,
graceful shutdown, and shared-Store wiring with the CLI's write semantics
(including mirror sync on API writes).

## Scope

- axum app: `/api/*` (TCK-0020 fills handlers), `GET /` + assets from
  `rust-embed`(`spa_dist`), history-API fallback for SPA routes.
- Bind `127.0.0.1:7878` default; clear startup log line with URL; `--no-open`.
- Ctrl-C/SIGTERM graceful shutdown; single Store connection serialized writes.
- Placeholder `index.html` ("SPA lands in TCK-0023") so the server is testable
  day one.

## Acceptance

- `ticket serve` starts, prints URL, serves `/` and `/api/health`, opens browser
  unless `--no-open`; port conflict → friendly error naming the port.
- Writes through API (once TCK-0020 lands) regenerate the mirror exactly like
  CLI writes (same hooks, same drift guard).
- SIGTERM exits cleanly (in-flight requests drain, ≤2 s).
- No interface binds beyond loopback (assert in test).
