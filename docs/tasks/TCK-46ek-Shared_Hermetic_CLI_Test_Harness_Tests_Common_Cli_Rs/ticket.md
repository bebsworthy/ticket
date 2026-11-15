---
id: TCK-46ek

title: 'Shared hermetic CLI test harness (tests/common/cli.rs)'

status: done
closed: 2026-11-15T17:17:47Z
status_changed: 2026-11-15T17:17:47Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: [TCK-q9f7, TCK-qhck]

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified 2026-11-15)

**36 test files** in `crates/ticket/tests/` spawn the binary (`Command::cargo_bin("ticket")` or `CARGO_BIN_EXE_ticket`). The draft counted 17 because it only grepped `CARGO_BIN_EXE`. Each file has its own wrapper: `fn ticket(…)` in 20 files, `struct Sandbox` in 24. They don't agree on the environment they set:

- **No `HOME`** in 14 files: `comments_cli`, `content_cli`, `import_cli`, `links_cli`, `list_cli`, `mirror_cli`, `reanchor_cli`, `search_cli`, `sync_cli`, `theme_cli`, `serve`, `spa_serve`, `sse`, `common/api.rs`. The draft's "16 of 17" is wrong. The binary reads `HOME` for the init home-refusal guard (`project/commands.rs:78`), the skill install (`skill/mod.rs:769,777`), the registry default (`project/registry.rs:113`) and the models default (`embed/model.rs:173`). git also reads it for `~/.gitconfig`.
- **Developer identity leaks**: `task_cli.rs:16-21`, `project_cli.rs:12-16` and `resolve_cli.rs:17-23` set neither `HOME` nor `GIT_CONFIG_GLOBAL`, and don't remove `TICKET_ACTOR`. Actor resolution (`actor.rs:152`) then picks up the developer's `TICKET_ACTOR` or git `user.name`. `TICKET_WORKTREE` is removed in only 12 files. Only `plan.rs:59` and `claim.rs:59` clear `XDG_CONFIG_HOME`.
- `common/api.rs:9-11` says every server gets `$HOME`. Neither `run_cli` (`:54-87`) nor `api_server_full` (`:147-180`) sets it, and `sse.rs:141` copies the same gap.
- Nothing forces a cwd. `cli_exec.rs:160-170` records the time this bit: the walk-up reached the dogfood project.
- Docs that describe the wrong state: `task_cli.rs:1-6` (claims the registry is hermetic) and CONVENTIONS "Hermetic runs" (claims `ticket()` in `cli_exec.rs` is the pattern).
- `e2e_loop.rs:18` runs `sh` with the parent env. The script unsets only `TICKET_PROJECT`, so `TICKET_ACTOR` and the git identity still leak.

## Scope

**In:** one shared world type plus the CLI spawner; migrate every binary-spawning file, including the `ticket serve` spawners and the `sh`/`script(1)` drivers; delete the private copies; update the docs.

**Out:** the in-process engine `Sandbox` (TCK-bwvx); merging test binaries (TCK-q9f7); changing assertions (TCK-qhck, TCK-p9cs).

## Design

`tests/common/world.rs` — **the type shared with TCK-bwvx** (whichever ticket lands first creates it):

```rust
pub struct World { root: TempDir }          // root/home, root/projects.toml, root/models
impl World {
    pub fn new() -> World;
    pub fn home(&self) -> PathBuf;
    pub fn registry(&self) -> PathBuf;
    pub fn models(&self) -> PathBuf;
    pub fn dir(&self, name: &str) -> PathBuf; // root/<name>, created; never under home
    pub fn command(&self, program: impl AsRef<OsStr>) -> std::process::Command; // hermetic env, see below
}
```

`World::command` calls `env_clear()`, then sets only:
- `PATH` and `TMPDIR` (inherited)
- `HOME`, `TICKET_REGISTRY` and `TICKET_EMBED_MODELS_DIR` (the world paths)
- `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`
- `LC_ALL=C`

Every other variable is dropped: `TICKET_*`, `XDG_*`, `RUST_LOG`, `EDITOR`, `TICKET_ACTOR`. TCK-bwvx's `Sandbox` holds a `World` and runs `init_with(…, world.home(), …)` in-process, so CLI and engine tests can share one world, for example a project initialized through the CLI and then inspected through `resolved()`.

`tests/common/cli.rs`:

```rust
pub const BIN: &str = env!("CARGO_BIN_EXE_ticket");
pub struct Cli<'w> { world: &'w World, cwd: PathBuf, env: Vec<(String, String)>, stdin: Option<Vec<u8>> }
impl World { pub fn cli(&self, cwd: &Path) -> Cli<'_>; }   // cwd is required, and must be inside the world
impl Cli<'_> {
    pub fn actor(self, name: &str) -> Self;          // TICKET_ACTOR
    pub fn env(self, k: &str, v: &str) -> Self;      // explicit opt-in (poison hooks, TICKET_PROJECT)
    pub fn stdin(self, bytes: impl Into<Vec<u8>>) -> Self;
    pub fn run<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(self, args: I) -> Out;
}
pub struct Out { pub code: i32, pub stdout: String, pub stderr: String }
impl Out { pub fn ok(&self) -> &Self; pub fn code(&self, c: i32) -> &Self; pub fn json(&self) -> serde_json::Value; }
```

`common/api.rs` `run_cli`, `api_server*` and `sse.rs spawn_server` build on `World::command`. The `Ids` placeholder translation stays a layer above the harness (`common/ids.rs`).

**Migration order**, one commit per group so failures bisect:
1. `world.rs` and `cli.rs`, plus guard tests.
2. `common/api.rs`, `serve`, `sse`, `spa_serve`.
3. The `*_cli.rs` files.
4. The remaining binary suites: `claim`, `plan`, `kill_points`, `mirror_lock`, `perf`, `similar`, `embed`, `assets`, `checkout`, `merge_driver`, `duplicate_ids`, `fresh_db`, `init_gitignore`, `worktree_cli`, `skill_cli`.
5. `e2e_loop.rs`: run `sh` through `World::command`. Also add `unset TICKET_ACTOR TICKET_WORKTREE` and the `GIT_CONFIG_*` exports to the top of `scripts/e2e-loop.sh` so a manual run is hermetic too.

Exception: `worktree_cli.rs` and `checkout.rs` set `TICKET_WORKTREE` on purpose and keep doing so through `.env()`.

## Contract impact

None. No CLI, golden, schema or SPEC change. Docs: CONVENTIONS "Hermetic runs" points at `common/cli.rs`, and ARCHITECTURE §6 gets one line on `common/`.

## Acceptance criteria

- Outside `tests/common/`, no file contains `cargo_bin(` or `CARGO_BIN_EXE_ticket`. A source-scan test in `common/cli.rs` enforces this.
- A guard test spawns `/usr/bin/env` through `World::command` and asserts that the child environment is exactly the allowlist and that `HOME` is inside the world root.
- A guard test runs `ticket --json task <ID> claim` with no `.actor()` and checks it fails with the "no actor" error. That proves neither git identity nor `TICKET_ACTOR` reaches the child.
- The test count does not drop: `cargo test 2>&1 | grep 'test result'` sums match before and after.

## Gates

`just check`, `cargo test --features embeddings`, the perf leg (`perf.rs` is migrated), and `scripts/e2e-loop.sh`.

## Risks / open points

- `env_clear` can break a suite that relied silently on an inherited variable. Fix it with an explicit `.env()` in that suite, never by widening the allowlist.
- macOS `TMPDIR` is per-user. It is inherited deliberately, because tempfile and git need it.
- If TCK-bwvx lands first, this ticket adopts its `world.rs` unchanged and adds only `command`/`cli`.
