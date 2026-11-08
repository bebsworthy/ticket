---
id: TCK-0023
title: SPA foundation
status: done
theme: web-ui
release: 3
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T22:03:01Z
closed: 2026-08-25T22:03:01Z
status_changed: 2026-08-25T22:03:01Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-25T22:03:01Z
revision: f3a4253ee58f198d
blocks: [TCK-0024, TCK-0025, TCK-0028]
related: []
parent:
---

# Description

The web app's skeleton per the Q-024 SPA decision: framework + build tooling
(React or Svelte — final call lands with the TCK-0022 ADR pair decision),
project switcher, client-side routing (board ⇄ ticket detail), typed API client
over TCK-0020, SSE wiring with the auto-refresh fallback, markdown rendering with
sanitization, and the shared design system (tokens, layout, status colors) the
feature tickets build on.

## Scope

- `spa/` package (vite + TS), embedded via TCK-0019's rust-embed contract
  (`dist/`, dev proxy to `ticket serve`).
- Routes: `/:code` (board), `/:code/t/:id` (detail), `/:code/themes`, `/:code/q`
  (open questions inbox).
- API client with envelope unwrapping, error surfaces (incl. 409 `details.
  commands` rendering for sync conflicts), SSE hook + fallback.
- Markdown renderer (sanitized) + status/theme/release primitives.

## Acceptance

- `ticket serve` + dev proxy hot-reloads; production build served from the
  binary with no node present at runtime.
- Switcher lists registry projects; deep links work (history fallback).
- Sync-conflict 409 renders the suggested commands verbatim (TCK-0018 contract).
- No `innerHTML` with unsanitized markdown anywhere (DOMPurify or framework
  equivalent, test-enforced).
