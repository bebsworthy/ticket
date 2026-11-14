---
id: TCK-nzvb
was: TCK-0023

title: SPA foundation

status: done
closed: 2026-08-25T22:03:01Z
status_changed: 2026-08-25T22:03:01Z

theme: web-ui

release: 3

created: 2026-08-24T18:00:00Z

blocks: [TCK-g1d6, TCK-gfz4, TCK-neb2]

related: []

parent:

rank:
---

# Description

The web app's skeleton per the Q-024 SPA decision: framework + build tooling
(React or Svelte — final call lands with the TCK-590w ADR pair decision),
project switcher, client-side routing (board ⇄ ticket detail), typed API client
over TCK-f0ns, SSE wiring with the auto-refresh fallback, markdown rendering with
sanitization, and the shared design system (tokens, layout, status colors) the
feature tickets build on.

## Scope

- `spa/` package (vite + TS), embedded via TCK-pjvc's rust-embed contract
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
- Sync-conflict 409 renders the suggested commands verbatim (TCK-3td8 contract).
- No `innerHTML` with unsanitized markdown anywhere (DOMPurify or framework
  equivalent, test-enforced).
