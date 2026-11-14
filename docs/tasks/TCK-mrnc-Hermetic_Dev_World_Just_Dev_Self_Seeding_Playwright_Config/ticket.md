---
id: TCK-mrnc

title: 'Hermetic dev world: just dev + self-seeding Playwright config'

status: done
closed: 2026-11-14T16:55:08Z
status_changed: 2026-11-14T16:55:08Z

theme:

release:

created: 2026-11-14T16:47:48Z

blocks: []

related: []

parent:

rank:
---

# Description

## Problem
Manual probing relied on a KITE project registered in the developer's REAL `~/.config/ticket/projects.toml` (now unregistered — its folder was gone). The stock Playwright config runs `ticket serve` from the repo root with the real `HOME`, so the shared-server specs (smoke, similar) serve the live dogfood project and the real registry; CI seeds by registering the checkout.

## Change
- `scripts/dev-world.sh` + `just dev`: a hermetic world under `target/dev-world/` (HOME, TICKET_REGISTRY, TICKET_EMBED_MODELS_DIR), KITE seeded once with a small fixture, then `ticket serve` on :7878. `just dev-reset` wipes it; `just dev-env` prints the exports for a shell.
- `spa/playwright.config.ts` builds its own temp world at config load (main process only), seeds a project, and serves it — `npx playwright test` never sees the dogfood project or the real registry. smoke.spec stops hard-coding `/TCK`. CI's register+sync seeding step goes away.
- `just e2e`: build SPA prerequisites + run Playwright.
- AGENTS.md / CONVENTIONS / build.md: "use KITE" → "use `just dev`".

## Done when
`just check` green, Playwright green (no real HOME touched), `just dev` serves KITE with seeded tickets.
