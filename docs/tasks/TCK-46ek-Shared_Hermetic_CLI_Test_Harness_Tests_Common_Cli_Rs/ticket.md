---
id: TCK-46ek

title: 'Shared hermetic CLI test harness (tests/common/cli.rs)'

status: backlog
closed:
status_changed: 2026-11-15T11:35:23Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: [TCK-q9f7, TCK-qhck]

related: []

parent: TCK-k2c1

rank: 5898240
---

# Description

## Problem
Binary-spawning tests each roll their own wrapper (~17 `fn ticket()`/`Command::new(BIN)` copies, 24 `struct Sandbox`, 27 files calling `init_with`). The copies disagree:
- 16 of 17 files that spawn the binary never set `HOME` (e.g. `task_cli.rs`, `resolve_cli.rs`, `project_cli.rs`, `skill_cli.rs`, `serve.rs`, `sse.rs`, `kill_points.rs`, `claim.rs`), so they can read the real `~/.config/ticket` (AGENTS.md ground rule). The binary reads HOME in `project/commands.rs:78`, `skill/mod.rs:769`, `embed/model.rs:173`.
- Several don't neutralize `GIT_CONFIG_GLOBAL` / `TICKET_ACTOR` / `TICKET_PROJECT` / `TICKET_WORKTREE` — actor and project leak from the developer environment.
- Nothing forces `.current_dir()`; forgetting it walks up to the dogfood `.ticket/` (already bit once, `cli_exec.rs:166-170`).
- `common/api.rs:9-11` doc claims HOME is set; `api_server_full` (`:172-180`) and `sse.rs spawn_server` (`:158-166`) don't.

## Fix
One `tests/common/cli.rs`: `Cli::new(world)` that *requires* a cwd, always sets `HOME`, `TICKET_REGISTRY`, `TICKET_EMBED_MODELS_DIR` (all under the world's tempdir), clears `TICKET_*`/`GIT_CONFIG_*` and sets an explicit actor; returns `Out { code, stdout, stderr }` with helpers (`ok()`, `fails(code)`, `json()`). Same env for the server spawner in `common/api.rs`. Migrate every binary-spawning file to it; delete the private copies.

## Acceptance
- `grep -l CARGO_BIN_EXE_ticket tests/*.rs` shows only `common/` constructing `Command`.
- A guard test: run the suite with `HOME` pointing at a dir containing a poisoned `~/.config/ticket` registry → nothing reads it (or: harness asserts HOME is inside the tempdir).
- `just check` green.
