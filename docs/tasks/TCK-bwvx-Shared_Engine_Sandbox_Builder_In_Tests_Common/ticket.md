---
id: TCK-bwvx

title: Shared engine Sandbox builder in tests/common

status: done
closed: 2026-11-15T17:42:49Z
status_changed: 2026-11-15T17:42:49Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: [TCK-q9f7]

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem

Every in-process engine suite under `crates/ticket/tests/` writes its own project setup. Counts checked on 2026-11-15:

- `fn sandbox` appears in **29** files and `struct Sandbox` in **24**. `fn new_ticket` appears in **29**. `struct World` appears in **11** (the draft missed this; the binary-driven files, which 46ek owns).
- `fn owned_dir` ×13, `fn git(`/`git_raw` ×12, `fn git_available` ×6, `fn commit_all` ×6, `fn pull` ×6, `fn clones`/`clones_with` ×4 (`board_rank`, `discussion_sync`, `history_log`, `shared_state_sync:209`), `fn copy_tree` ×4 (`board_rank`, `duplicate_ids`, `fresh_db`, `perf`).
- 27 files call `init_with(...)` by hand. Each passes its own tempdir home and registry.
- The copies have drifted. `status_history.rs:97` `owned_dir` has no `is_dir()` filter, while `import.rs:79` and `mirror.rs:177` have one. `perf.rs` `copy_tree` uses read+write, the other three use `fs::copy`. The `clones` helpers take different seeding inputs: titles, titles+attributes, desc+attributes, or titles+closure.
- `common/` holds only `Fixture` (`mod.rs`), `ids.rs` and `api.rs`. 12 files work around this with `#[path = "common/ids.rs"] mod ids;` (`board_order_cli`, `comments_cli`, `links_cli`, `links_commands`, `kill_points`, `links_store`, `list_cli`, `similar:322`, `questions_commands`, `questions_store`, `sync`, `sync_cli`).

## Scope

**In:** shared helpers for in-process engine setup, git and two-clone worlds. Migrate every in-process suite to them and remove every `#[path]` hack.

**Out:**
- The binary-spawning `Cli` wrapper, its env scrubbing, and the 11 `struct World` copies in binary-driven files. TCK-46ek owns those.
- Deleting duplicated tests (TCK-p9cs) and removing sleeps such as `next_second()` (TCK-9zgt).
- Moving files into consolidated binaries (TCK-q9f7).

## Design

New modules, each declared from `common/mod.rs`:

- **`common/world.rs`, shared with TCK-46ek.** `pub struct World { root: TempDir }` with `home()`, `registry_path()` (`root/registry/projects.toml`), `models_dir()`, `dir(name) -> PathBuf` and `registry() -> Registry`. It creates `home/` eagerly. Whichever of bwvx or 46ek lands first creates this file with exactly this surface, and the other builds on it. 46ek's `Cli::new(&World)` derives its env from it. bwvx's `Sandbox` owns one.
- **`common/sandbox.rs`.** `Sandbox::builder()` takes `.code("TCK")` (default `TCK`), `.task_dir(rel)`, `.at(path)` (a project dir inside the world, the default is `world.dir("p")`), `.git()` (runs `git init -b main` plus `/.ticket/` in `.gitignore` before init) and `.id_seed(u64)`. `.build()` returns a `Sandbox { world, root }`. The builder calls `init_with(code, root, task_dir, false, world.home(), &env::temp_dir(), &mut world.registry())`. Methods are `resolved()`, `root()`, `task_dir()` and `world()`. Free functions:
  - `new_ticket(&mut ResolvedProject, title) -> String`, plus `new_ticket_as(…, status)`. These return the id only. Callers that use `Ids` call `ids.learn(&id)` themselves, which keeps the thread-local `IDS` statics out of common.
  - `owned_dir(&ResolvedProject, id) -> PathBuf`, with the `is_dir()` filter, sorted, asserting exactly one match.
  - `copy_tree(from, to)`.
- **`common/git.rs`.** `git_raw` and `git`, using the hermetic env the copies already use (`GIT_CONFIG_GLOBAL=/dev/null`, `GIT_CONFIG_NOSYSTEM=1`, fixed author and committer). Also `commit_all`, `pull(dir) -> bool` (true on conflict) and `require_git()`.
- **`common/clones.rs`.** `TwoClones::builder().titles(&[..]).attributes(bool).seed(|a, ids| …).build()` returns `{ world, a_path, b_path, a, b, ids }`. It merges the four `clones*` bodies: A is seeded, synced and committed; B is cloned and adopted; the builder asserts B's `git status --porcelain` is empty, then wires A's `origin`.
- **`#![allow(dead_code)]`** moves to `common/mod.rs`. Every suite uses `mod common;`.

**Migration order.** Each step is one commit and must pass `cargo test`:

1. Land `common` with no users.
2. Migrate the simple in-process `sandbox()` users: `import`, `mirror`, `sync`, `resolve`, `status_*`, `mirror_eof`, `mirror_layout`, the `*_commands` files, `board_order_cli`, `questions_store`, `links_store`, `embed`, `similar`.
3. Migrate the git and clone suites: `board_rank`, `discussion_sync`, `history_log`, `shared_state_sync`.
4. Handle `copy_tree` in `duplicate_ids`, `fresh_db` and `perf`. These are binary-driven, so coordinate with 46ek: they use the common fn but keep 46ek's world.
5. Remove the `#[path]` hacks.

## Contract impact

None. Tests only. No goldens, SPEC, CI or justfile change.

## Acceptance criteria

- `git grep -nE '^fn (sandbox|new_ticket|owned_dir|git_available|commit_all|pull|clones|clones_with|copy_tree)\b' crates/ticket/tests/*.rs` is empty, except for suite-specific helpers that carry a different name.
- `git grep -n '#\[path' crates/ticket/tests` is empty.
- `git grep -n 'init_with(' crates/ticket/tests/*.rs` only shows tests that exercise `init` itself (`project.rs` and similar).
- The total test count (sum of `test result:` passed+ignored) is unchanged from before the migration. Record both numbers in the PR.

## Gates

`just check`, `cargo test --features embeddings` (because `embed.rs` and `similar.rs` migrate), and `scripts/e2e-loop.sh` (the clone helpers touch sync behaviour under test).

## Risks / open points

- **`require_git()` behaviour (default chosen).** The current copies silently `return` when git is missing. That hides tests in a broken environment, and CI always has git. Default: panic with a clear message unless `TICKET_TEST_SKIP_GIT=1` is set.
- **Merge conflicts with p9cs and 46ek,** which edit the same files. Land bwvx steps 1–2 before p9cs prunes, or rebase p9cs onto it.
- **`IDS` learning.** Some suites rely on `new_ticket` calling `IDS.learn`. Grep each migrated file for `IDS.with` placeholders and add the explicit `learn` call.
