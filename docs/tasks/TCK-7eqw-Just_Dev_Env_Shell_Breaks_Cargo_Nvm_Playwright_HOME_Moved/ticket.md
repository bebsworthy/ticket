---
id: TCK-7eqw

title: 'just dev-env shell breaks cargo/nvm/Playwright (HOME moved)'

status: done
closed: 2026-11-15T23:16:15Z
status_changed: 2026-11-15T23:16:15Z

theme: quality

release:

created: 2026-11-15T21:47:06Z

blocks: []

related: []

parent:

rank:
---

# Description

## Problem
`eval "$(just dev-env)"` (justfile `dev-env` → `scripts/dev-world.sh env`) prints `export HOME=<world>/home` (scripts/dev-world.sh:27) and nothing else for the toolchain. In that shell:
- **cargo is dead.** `~/.cargo/bin/cargo` is a rustup proxy; with HOME moved it looks for `$HOME/.rustup/settings.toml` and fails with `rustup could not choose a version of cargo to run … no default is configured`. Verified: `env HOME=<tmp> ~/.cargo/bin/cargo --version` fails; adding `RUSTUP_HOME=~/.rustup CARGO_HOME=~/.cargo` fixes it (cargo 1.99.1). Without `CARGO_HOME` cargo would also use an empty registry cache under the fake HOME.
- **Playwright browsers** default to `~/Library/Caches/ms-playwright` (macOS) / `~/.cache/ms-playwright` (Linux) — HOME-derived, so `just e2e` cannot launch Chromium. playwright.config.ts:42-43 already relies on "the runner keeps the real HOME".
- **npm cache** (`~/.npm`) moves, so `npm ci` in `just spa` re-downloads into the world.
- **nvm**: correction to the draft — the justfile uses `${NVM_DIR:-$HOME/.nvm}` (check-spa/spa/e2e recipes) and an interactive profile normally exports an already-expanded `NVM_DIR`, which survives the eval. It only breaks when `NVM_DIR` is not exported. Pin it anyway, for robustness.

## What the binary reads from HOME
All through `project::home_dir()` (crates/ticket/src/project/mod.rs:38):
- registry: `<home>/.config/ticket/projects.toml`, unless `TICKET_REGISTRY` is set (project/registry.rs:112-115);
- models: `<home>/.cache/ticket/models`, unless `TICKET_EMBED_MODELS_DIR` is set (embed/model.rs:167-174);
- init/register home-refusal guard (project/commands.rs:43,77,577);
- `skill install/uninstall` writes the zcode skill to `<home>/.agents/skills/ticket/SKILL.md` (skill/mod.rs:253,769,777) — the **only path not covered by an env override**;
- indirectly, `git config user.name` for the actor (actor.rs) reads `~/.gitconfig`.

## Decision: keep the hermetic HOME, pin the toolchain dirs (option A)
Not moving HOME (option B) would make `ticket skill install` in the dev shell write into the real `~/.agents/skills`. It would also break the documented AGENTS.md rule "export HOME=<tmp>/home". It would make any future HOME-derived path a silent leak. Option A keeps the invariant and costs five lines.

## Scope
In: `scripts/dev-world.sh` `exports()`, plus the `docs/DEVELOPMENT.md` "hermetic dev world" section.
Out: `hermetic()` and `seed` (they run the binary only, and need no toolchain). Out: the playwright config / `e2e/fixture.ts` `hermeticEnv` (the server env stays scrubbed). Out: no binary change.

## Design
In `exports()`, before the HOME line, resolve the real values from the *calling* shell's env and print them:
```bash
real_home="$HOME"
case "$(uname -s)" in Darwin) pw_default="$real_home/Library/Caches/ms-playwright" ;; *) pw_default="${XDG_CACHE_HOME:-$real_home/.cache}/ms-playwright" ;; esac
printf 'export RUSTUP_HOME=%q\n'             "${RUSTUP_HOME:-$real_home/.rustup}"
printf 'export CARGO_HOME=%q\n'              "${CARGO_HOME:-$real_home/.cargo}"
printf 'export NVM_DIR=%q\n'                 "${NVM_DIR:-$real_home/.nvm}"
printf 'export PLAYWRIGHT_BROWSERS_PATH=%q\n' "${PLAYWRIGHT_BROWSERS_PATH:-$pw_default}"
printf 'export npm_config_cache=%q\n'        "${npm_config_cache:-$real_home/.npm}"
```
Guard: if `$HOME` already equals `$world/home` (a re-eval inside the dev shell), skip the re-derivation and keep the existing values. The point is that a second `eval` doesn't pin `<world>/home/.rustup`. Concretely: when `HOME == $world/home`, print only the variables that are already set.

Comment the block: the binary never reads these; the toolchain needs the real ones.

DEVELOPMENT.md: one sentence under the `eval "$(just dev-env)"` line. It says the shell keeps cargo/rustup/nvm/Playwright/npm pointed at the real installs, and that `cargo build`, `just e2e` and `just check` work there. Mention that `git config user.name` is unset there (the actor is null) unless `TICKET_ACTOR` is set.

## Contract impact
None for the CLI, goldens, MD_FMT_VERSION or SPEC. The justfile and CI are unchanged (CI only calls `seed`). Add a CHANGELOG line under the dev-tooling heading.

## Acceptance criteria
1. In a fresh shell: `eval "$(just dev-env)"`. Then `cargo build --bin ticket`, `just e2e smoke.spec.ts` and `ticket list` all succeed. `ticket list` shows only KITE.
2. `ticket project list` in that shell lists only KITE; the real `~/.config/ticket/projects.toml` mtime is unchanged.
3. `ls <world>/home` shows no `.rustup`, `.cargo`, `.npm` or `Library/Caches/ms-playwright` after the run, so nothing toolchain-related lands in the world.
4. Running `eval "$(just dev-env)"` a second time in the same shell keeps `RUSTUP_HOME` pointing at the real `~/.rustup`.
5. `bash -n scripts/dev-world.sh` passes; `shellcheck` is clean if available.

## Gates
`just check` (sanity; no Rust change), and `just e2e smoke.spec.ts` run from inside the dev-env shell (this is the AC proof). Do not run `just dev` against :7878 if a server is already running there; the AC need only `dev-env` plus `seed` (`scripts/dev-world.sh seed`).

## Risks / open points
- Users with a non-default rustup (Homebrew rustup, a custom `RUSTUP_HOME` that is not exported) are covered by the `${VAR:-default}` fallbacks only when the var is exported.
- `~/.npmrc` (registry auth) is not pinned; public `npm ci` doesn't need it. Add `npm_config_userconfig` only if someone hits it.
- Optional, not in scope: pinning `GIT_CONFIG_GLOBAL` would give dev-world writes a real actor. It's left out so the world stays anonymous.
