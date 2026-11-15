---
id: TCK-8rk1

title: 'Fix dead and colliding Playwright checks (board per-card regex, port 7889)'

status: backlog
closed:
status_changed: 2026-11-15T11:35:23Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank: 5832704
---

# Description

## Problem
- `spa/e2e/board.spec.ts:139` collects per-card requests with `/^\/api\/tasks\/[^/]+/`. Since TCK-nmah every request is `/api/projects/BRD/tasks/…`, so `perCard` is always empty and `expect(perCard).toEqual([])` can never fail — the N+1 guard is dead.
- `spa/e2e/palette.spec.ts:35` and `spa/e2e/themes.spec.ts:25` both default to port `7889`. `fullyParallel:false` only orders tests within a file; files still spread across workers, so the two specs can collide (EADDRINUSE). CI `retries: 1` (`playwright.config.ts:60`) masks it.

## Fix
- Match `^/api/projects/[^/]+/tasks/[^/?]+` (and prove it bites: temporarily force a per-card fetch, see it fail).
- Give every spawned spec server `--port 0` and parse the bound port from the startup line (as the Rust fixtures do), or at minimum distinct defaults. Grep all specs for other hard-coded ports.

## Acceptance
- The per-card assertion fails when a per-card request is introduced.
- No two specs can bind the same port; `just e2e` green with `--workers=4` locally, 3 consecutive runs.
