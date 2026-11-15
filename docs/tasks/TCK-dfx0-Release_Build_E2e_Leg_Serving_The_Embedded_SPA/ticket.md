---
id: TCK-dfx0

title: Release-build e2e leg serving the embedded SPA

status: backlog
closed:
status_changed: 2026-11-15T11:35:24Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: [TCK-wjqn]

parent: TCK-k2c1

rank: 6815744
---

# Description

## Problem
Playwright always runs the debug binary with `TICKET_SPA_DIR` pointing at disk (`playwright.config.ts:49`), so the rust-embed path that ships to users is never exercised in a browser; `spa_serve.rs` only checks it at HTTP level.

## Fix
CI job (or a project in playwright.config) that builds `cargo build --release`, unsets `TICKET_SPA_DIR`, and runs the smoke + journey specs against it.

## Acceptance
- CI runs at least the smoke/journey specs against a release binary with no SPA dir on disk.
