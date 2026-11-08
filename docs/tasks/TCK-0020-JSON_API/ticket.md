---
id: TCK-0020
title: JSON API
status: done
theme: web-ui
release: 3
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T18:11:18Z
closed: 2026-08-25T18:11:18Z
status_changed: 2026-08-25T18:11:18Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-25T18:11:18Z
revision: 269d756dda49b299
blocks: [TCK-0021, TCK-0022, TCK-0023]
related: [TCK-0009]
parent:
---

# Description

The REST surface the SPA (and any other client) talks to, mirroring the CLI's
capabilities 1:1: projects, tickets CRUD + content, comments, questions
(lifecycle incl. approve/answer/resolve), links, themes, search, sync report.
Handlers are thin: they validate input and call the same store helpers the CLI
uses, so behavior (mirror sync, FTS, re-anchoring, invariances) is identical by
construction.

## Scope

- Resource routes (below) with the CLI's JSON envelope on every response.
- Error mapping: same codes as CLI exit semantics (`NotFound`, `Conflict`,
  `Invalid` → HTTP 404/409/422 + envelope error body).
- Multi-project read surface for the switcher (registry listing, per-project
  routing via header `X-Ticket-Project`).

## Acceptance

- Every CLI markdown capability has an API path with the same guards and the
  same postconditions (parity test: run CLI op and API op on twin DBs, dump
  tables + mirror trees, assert equal).
- Unknown route/method → envelope-shaped 404/405 (SPA never sees raw axum errors).
- `GET /api/health` returns versions (app, schema, md_fmt) — no side effects.
