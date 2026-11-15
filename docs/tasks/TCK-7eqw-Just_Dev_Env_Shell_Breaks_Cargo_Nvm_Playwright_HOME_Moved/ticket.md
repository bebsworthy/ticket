---
id: TCK-7eqw

title: 'just dev-env shell breaks cargo/nvm/Playwright (HOME moved)'

status: backlog
closed:
status_changed: 2026-11-15T21:47:06Z

theme: quality

release:

created: 2026-11-15T21:47:06Z

blocks: []

related: []

parent:

rank: 5963776
---

# Description

## Problem
`eval "$(just dev-env)"` exports `HOME=target/dev-world/home`. In that shell the toolchain stops working:
- `rustup` / `cargo` lose `~/.rustup` and `~/.cargo`, so `cargo` fails outright.
- `nvm`, the Playwright browser cache and npm's cache are no longer found.

So the documented "a shell inside the dev world for CLI pokes" only works for the prebuilt binary. `just e2e` and `cargo` can't run in it. Found during TCK-thyp, where the proof run had to point `RUSTUP_HOME`, `CARGO_HOME`, `NVM_DIR`, `PLAYWRIGHT_BROWSERS_PATH` and `npm_config_cache` back at the real locations.

## Fix
Have `dev-env` (scripts/dev-world.sh) export `RUSTUP_HOME`, `CARGO_HOME`, `NVM_DIR`, `PLAYWRIGHT_BROWSERS_PATH` and `npm_config_cache` pinned to the real locations, alongside the hermetic HOME, TICKET_REGISTRY and TICKET_EMBED_MODELS_DIR. Alternatively, stop moving HOME and rely on `TICKET_REGISTRY` plus the hermetic project. Document the result in DEVELOPMENT.md.

## Acceptance
- In an `eval "$(just dev-env)"` shell, `cargo build`, `just e2e smoke.spec.ts` and `ticket list` all work.
- `ticket` still resolves only dev-world projects.
- The real `~/.config/ticket` is untouched.
