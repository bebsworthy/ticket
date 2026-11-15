---
id: TCK-q9f7

title: Consolidate the 81 integration-test files into 6 test targets

status: done
closed: 2026-11-15T22:50:16Z
status_changed: 2026-11-15T22:50:16Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem

Measurements were taken on 2026-11-15 on the 12-core dev machine.

- **The binary count is off.** `crates/ticket/tests/` has **81** test files, not 84; the draft counted the `common/`, `golden/` and `fixtures/` directories. `cargo test` builds 83 executables in all: the 81 test files plus the lib and bin unit-test binaries.
- **Binary sizes are stale in the draft.** With `[profile.dev] debug = false` (root `Cargo.toml:20`), the current set totals **604 MB**; the largest is 15 MB, against the draft's "27–36 MB each". The 9.1 GB in `target/debug/deps` is 477 stale executables from old hashes. Consolidating does not reclaim it; only a one-off `cargo sweep` or a `rm` of old artifacts does, and never `cargo clean` (AGENTS.md).
- **Relink cost.** After touching a lib file, relinking all 83 binaries takes **5.5 s wall / 29 s user**.
- **The real cost is serial execution.** `cargo test` runs the binaries one after another. Wall time is **174 s**, and the binaries' own run times add up to 156 s. The largest:

  | Binary | Run time | Tests |
  |---|---|---|
  | `fuzz_parsers` | 59 s | 1 |
  | `api` | 19 s | |
  | `e2e_loop` | 10 s | 2 |
  | `merge_driver` | 9.9 s | |
  | `history_log` | 7.1 s | |
  | `checkout` | 6.4 s | |
  | `sse` | 6.3 s | |
  | `mirror_cli` | 5.2 s | |
  | `discussion_sync` | 5.2 s | |
  | `mirror_lock` | 4.3 s | |

  Most binaries leave 11 of the 12 cores idle.
- **Baseline count: 1152 passed, 9 ignored** (the perf tests).
- **Names don't match what files do.**
  - Some `*_cli.rs` files run in-process: `board_order_cli` uses no binary at all.
  - Binary-driven suites sit among engine suites: `checkout`, `merge_driver`, `fresh_db`, `duplicate_ids`, `claim`, `plan`.
  - Bare names: `store`, `parents`, `plan`.

## Scope

**In:** six test targets, a consistent naming scheme, doc updates, and the hazards listed below.

**Out:** removing duplicate helpers or tests (TCK-bwvx, TCK-46ek, TCK-p9cs) and removing sleeps (TCK-9zgt). This ticket stays blocked by bwvx and 46ek, so that their edits land on the old paths first and the file moves are pure `git mv` plus `mod` lines.

## Design

Each target is `tests/<t>/main.rs`. It declares `#[path = "../common/mod.rs"] mod common;`; these six lines are the only `#[path]` uses allowed. It then declares `mod <area>;`, with nested `mod.rs` per area. Test names become `<area>::<file>::<test>`, for example `cargo test --test engine sync::core::`.

**`engine`** — in-process library tests, 41 files:
- `store/`: `open` (store.rs), `tickets` (task_store), `claim` (claim_store), `comments` (comments_store), `content` (content_store), `links` (links_store), `questions` (questions_store), `themes` (theme_store), `fts` (fts_store), `status_changed`, `ids`, `hashes`
- `commands/`: `task`, `comments`, `content`, `links`, `list`, `questions`, `theme`, `brief` (each from `*_commands`), and `order` (board_order_cli, renamed)
- `mirror/`: `core` (mirror.rs), `eof`, `layout`, `import`, `status_history`, `board_rank`
- `sync/`: `core` (sync.rs), `resolve`, `discussion`, `shared_state`, `history_log`, `seed_history`
- `project/`: `core` (project.rs), `worktree`
- top level: `parents`, `search`, `assets`, `reanchor`, `skill`, `fuzz` (fuzz_parsers; its 59 s now overlaps everything else)

**`cli`** — spawns the binary, 28 files:
- `cli/<command>.rs` from each `*_cli`: `task`, `comments`, `content`, `import`, `index`, `links`, `list`, `mirror`, `project`, `reanchor`, `resolve`, `search`, `similar_stub` (similar_cli), `skill`, `sync`, `theme`, `worktree`
- also `exec` (cli_exec), `claim`, `plan`, `fresh_db`, `duplicate_ids`, `init_gitignore`, `checkout`, `merge_driver`, `e2e_loop`
- feature-gated, moved from inner `#![cfg]` to `#[cfg(...)] mod` lines: `embed` and `similar` with `#[cfg(feature = "embeddings")]`; `index` and `similar_stub` with `#[cfg(not(...))]`

**`server`** — 6 files: `api`, `parity`, `plan` (plan_api), `sse`, `serve`, `spa` (spa_serve).

**`contract`** — frozen-contract checks, 3 files: `render_golden`, `cli_tree`, `envelope`. The target is not named `golden`, because `tests/golden/` is the golden data directory that `scripts/check-goldens.sh:15` hard-codes. Leave that directory where it is.

**`crash`** — 2 files: `kill_points` and `mirror_lock`. Both SIGKILL or flock across processes and are sensitive to timing. They stay in their own binary so they don't compete with the CPU-heavy engine tests.

**`perf`** — `tests/perf.rs` stays a single-file target, unchanged. `cargo test --release perf_ -- --ignored --test-threads=1` still matches.

### Process-global state: hazards checked, and what to do

- **No test mutates the env or the cwd.** `git grep 'set_var|remove_var|set_current_dir'` finds only comments in `tests` and nothing in `src`. The comments are `cli_exec.rs:293` and `cli_tree.rs:897`, which document a `set_var` that has since been removed. **Guard:** add `disallowed-methods` for `std::env::{set_var, remove_var, set_current_dir}` to `clippy.toml` so the hazard can't come back.
- **Self re-exec.** `kill_points.rs:229-233` spawns `current_exe() --exact zz_txn_crasher_child`. Once the file is a module, the name is `kill_points::zz_txn_crasher_child`. Build the name from `module_path!()` with the crate segment stripped, so the next move can't break it silently. **Must change.**
- **Once-per-process statics in the library.** These are `resolution::resolve` `WARNED`/`NOTED` (`resolution.rs:153,189`), `lock::UNSUPPORTED_WARNED` (`lock.rs:74`) and `git_driver::BINARY` (`git_driver.rs:34`, set only by `main()`). No integration test reaches them in-process: no test calls `resolution::resolve` or `CliContext`, and `lock.rs` covers them in its own unit tests. Safe.
- **Path-keyed process caches.** These are `actor::GIT_CACHE`, `events::HUBS`, `git_state::packed_cache` and `resolution::CACHE`. Their keys are unique tempdir paths, so they are safe when shared.
- **Module statics in tests.**
  - `OnceLock` `WORLD`: `cli_exec:16`, `index_cli:23`, `similar_cli:45`
  - `perf:183` `FIXTURE`
  - `fts_store:33` `IDS`
  - `resolve_cli:680` `CALL`

  These stay per-module and are safe. The tempdirs they hold now live for the whole longer process (a leak that already existed).
- **Ambient env reads,** for example `project_cli.rs:180` and `skill_cli.rs:315` reading the real `HOME`. Merging doesn't change these; TCK-46ek fixes them.
- **More contention on timing-sensitive tests.** Suites such as `sse`, `serve`, `e2e_loop`, `merge_driver` and `checkout` used to run almost alone. They now run beside up to 11 other test threads. Any timeout tuned on an idle machine may flake. Coordinate with TCK-9zgt. If something flakes, prefer serializing it through a `static LOCK: Mutex<()>` scoped to that module over lowering `--test-threads`.

### Migration order

One commit per target, each green on its own: `contract` → `crash` → `server` → `cli` → `engine`.

## Contract impact

There is no CLI, golden or SPEC change. Docs and tooling to update:
- ARCHITECTURE §6, the "Notable integration suites" paragraph.
- `docs/DEVELOPMENT.md`: add the `--test <target> <area>::` filter examples.
- The `BLESS` hint changes to `BLESS=1 cargo test`, because both `render_golden` and `content_commands` honour `BLESS`. Update it in `docs/CONVENTIONS.md:41-42`, `scripts/check-goldens.sh:54`, `tests/common/mod.rs:19` and `render_golden.rs:6,53`.
- CI yaml and the justfile need no change: they run plain `cargo test`.
- Add a CHANGELOG line (dev-facing).

## Acceptance criteria

- `cargo test` builds at most 8 test executables. `ls crates/ticket/tests/*.rs` lists only `perf.rs`.
- The default leg still shows **1152 passed, 9 ignored**, and the `--features embeddings` count is unchanged. Record both numbers before and after in the PR.
- Wall time for `cargo test` with a warm build is ≤ 90 s, against a baseline of 174 s.
- Relink time after a no-op `touch` of a lib file is no worse than the 5.5 s baseline. The rebuild time after editing one test file (for example, add a comment to `engine/sync/core.rs`) is measured and recorded; it can only grow, so cap it at 30 s.
- The `clippy.toml` disallowed-methods guard is in place, and `just check` is green.
- `kill_points` passes 20× in a loop: `cargo test --test crash -- --test-threads=12`.

## Gates

`just check`, `cargo test --features embeddings`, the perf leg (because the target layout changes), and `scripts/e2e-loop.sh`.

## Risks / open points

- **Rebuild after a test edit gets slower.** A one-line edit now recompiles a ~22k-line `engine` crate instead of a ~700-line file. Measure it during the `engine` step. If it goes over 30 s, split `engine` into `store` and `engine` (7 targets).
- **More flakes under load.** See the hazards above. Run the full suite 5× before merging.
