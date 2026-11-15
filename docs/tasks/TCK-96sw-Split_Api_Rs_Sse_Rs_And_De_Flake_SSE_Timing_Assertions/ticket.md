---
id: TCK-96sw

title: Split api.rs / sse.rs and de-flake SSE timing assertions

status: done
closed: 2026-11-15T20:52:21Z
status_changed: 2026-11-15T20:52:21Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: [TCK-18yy, TCK-se8t]

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified 2026-11-15)

**Monoliths:** `tests/api.rs` is 2457 lines with 23 tests. `tests/sse.rs` is 2603 lines with 28 tests.

**Duplicated helpers:**
- The id-learning `r`/`request`/`run_cli` wrappers exist three times: `api.rs:16-105`, `sse.rs:36-115` (which learns only for `/api/projects/TCK/tasks`), and `parity.rs:37-120`.
- `send_sigterm`/`wait_within` exist twice: `serve.rs:251-273` and `sse.rs:649-670`.
- There are **six** `ticket serve` spawners, each with its own `Reply`/`http_get`:
  - `common/api.rs:149-216` (`api_server_full`)
  - `sse.rs:141-200` (`spawn_server`, a near-copy of the first)
  - `sse.rs:301-352` (`spawn_generation`)
  - `serve.rs:28-224`
  - `spa_serve.rs:29-170`
  - `similar.rs:1196`
- The draft missed that `parity.rs:222,241` re-implement `assert_worlds_equal`/`assert_error_envelopes_equal`, which already exist in `common/api.rs:559,577`.

**Timing:**
- Wall-clock latency asserts of < 1 s on a CLI-subprocess write: `sse.rs:290` (`expect_child_event`, which many tests use), `:856`, `:867`, `:1985`, `:2158`, `:2594`. Also < 2 s at `:1899`, and the shutdown < 1.9 s at `:1808`.
- About 25 absence checks of the form `next_frame(600–1500ms).is_none()` (for example `:761,778,901,933,1032,1048,1155,1220,1523,1606,1911,1990,2163,2288,2307`). These pass vacuously when a duplicate arrives late.
- TCK-18yy (`:2255`) likely flakes in its drain. `:2272-2275` discards up to two `task` frames with 2 s timeouts each. Under load, a late frame lands in the 700 ms absence window and fails it. This is a hypothesis; reproduce before relying on it.

**External tests:** there are **five** external-write tests (`:1960-2253`, not six): theme, sync-imports, asset, link and parent-replace. Theme, link and parent are near-identical single-write shapes. Asset is a 3-step lifecycle and sync is a different flow.

## Scope

**In:**
- Extract the shared helpers.
- Split api + sse into modules of **one** test binary.
- Point serve, spa_serve, parity, plan_api and similar at the shared spawner and client.
- Replace the absence windows with a sentinel barrier.
- Move the latency budgets to the perf leg.
- Table-drive the theme, link and parent external tests.
- Close TCK-18yy if the barrier fixes it.

**Out:**
- Hermetic env contents (HOME, `TICKET_*` clearing), owned by TCK-46ek.
- Moving serve.rs, spa_serve.rs, parity.rs and plan_api.rs into the binary (TCK-q9f7).
- New coverage (TCK-0pk8).

## Design

**Layout (fits TCK-q9f7's `tests/api/main.rs`):**
```
tests/api/main.rs   #[path = "../common/mod.rs"] mod common; mod tasks; mod discussion; mod relations; mod sync; mod routing; mod sse;
tests/api/{tasks,discussion,relations,sync,routing}.rs
tests/api/sse/{mod,contract,external,dedupe,resume,git}.rs
```
- This replaces two binaries with one (`--test api`; filter with `api sse::dedupe::`). TCK-q9f7 later adds `serve`, `spa_serve`, `parity` and `plan_api` as modules of this same binary, with no renames.
- Mapping:
  - tasks: CRUD, list, q-filter, closed-window, badges, strict bodies, purge, history, brief, stale-409, claim.
  - discussion: comments/questions lifecycles, inbox, legacy discussion ids.
  - relations: links/themes/search, both chain routes.
  - sync: the three sync routes, duplicate dirs, unadopted backlog.
  - routing: project path, legacy ids.
  - sse/contract: hello, idle, heartbeat, shutdown, project feed, unknown and unprefixed.
  - sse/external: CLI writes, child mutations, the external table, replayed discussion, plan events.
  - sse/dedupe: api child single, first-flip ×2, rapid bursts, theme/link single (18yy).
  - sse/resume: future id, stale restart, reconnect, hundred writes.
  - sse/git: the two HEAD tests.

**Shared helpers (`tests/common/`):**
- `learn.rs`: a thread-local `Ids` plus `r`, `fake`, `request`, `run_cli`, generalised from api.rs's version so it learns on any project.
- `serve.rs`:
  - `ServeOpts { shortcode, extra_projects, env, spa: Spa::Stub|Dist, models: Option<PathBuf> }`
  - `Server::spawn(opts) -> Server { port, root, registry_file, extra_roots, child }`
  - `Server::restart(&mut self)` (the old `spawn_generation`)
  - `sigterm()`, `wait_within(Duration) -> i32`
  - one `Reply` with `request`/`http_get`/`request_bytes`
  - The env setup calls the single hermetic-env function. If TCK-46ek has landed, use its `common/cli.rs`; otherwise keep today's env verbatim, in one place, so TCK-46ek edits only that place.
- `sse.rs`: `Frame`, `SseClient`, `parse_frame`, `find_frame_end`, moved verbatim from `sse.rs:354-648`.
- `common::api::api_server*` become thin wrappers over `Server::spawn`. Delete the copies in parity.rs (asserts), serve.rs, spa_serve.rs and similar.rs.

**Sentinel barrier** (replaces every `next_frame(t).is_none()` except `idle_stream_emits_nothing`, where silence *is* the contract):
```rust
/// Two CLI writes to a dedicated sentinel ticket; every frame up to the
/// second sentinel's must be exactly [sentinel1, sentinel2].
fn assert_quiet(client: &mut SseClient, server: &Server, sentinel: &str)
```
- Why it works: the watcher is one sequential task, and the broadcast is FIFO. A duplicate from the same reconcile as sentinel 1 arrives before sentinel 2, so two sentinels make the check airtight.
- Generous timeouts (10 s) apply only to waiting for *expected* frames.

**Latency:**
- Correctness tests wait up to 10 s.
- Add `perf_sse_cli_write_latency` to `tests/perf.rs` (release, `--ignored`, serial), keeping the < 1 s budget.
- Shutdown: assert the stream ends and the process exits within `SHUTDOWN_DEADLINE + 2 s`. The precise 2 s budget moves to perf.

**External table:**
- `[(name, setup, cli_args, event, kind)]` covers theme, link and parent, as one test that iterates the rows.
- Asset and sync stay as separate tests.

**Migration order** (one commit per step, green each time):
1. common helpers, old files switched over
2. sentinel and latency changes in place
3. move into `tests/api/`
4. external table
5. 18yy stress run

## Contract impact

None: no CLI, goldens, SPEC or CI yaml changes. The perf workflow already runs `perf_` tests. Update the test commands in ARCHITECTURE §6 and DEVELOPMENT.md (`cargo test --test api`).

## Acceptance criteria

- `rg -n "fn (spawn_serve|spawn_server|send_sigterm|wait_within|parse_frame)|struct (Reply|Serve|SseServer)" crates/ticket/tests --glob '!common/**'` returns nothing.
- `rg "is_none\(\)" tests/api/sse` returns only frame-field checks and `idle_stream_emits_nothing`.
- `rg "elapsed\(\) <" tests/api` returns nothing; the latency asserts live in `perf.rs`.
- Same test count as before (51 in api + sse).
- `for i in $(seq 50); do cargo test --test api sse:: || break; done` stays green while `cargo build --release` runs in parallel as load. Record the result on TCK-18yy and close it, or keep it open with the reproduction.

## Gates

`just check`, `cargo test --features embeddings`, and `cargo test --release perf_ -- --ignored --test-threads=1` (new perf test).

## Risks / open points

- Ordering with TCK-46ek: prefer landing after it; it is not a hard block. TCK-q9f7 should treat `tests/api/` as its api crate.
- The sentinel needs a pre-created sentinel ticket. Create it before `connect`, so its `created` frame isn't in the stream.
- Server-side dedupe has a 25 ms `EMIT_GRACE` race for writers outside the mirror lock (plan and claim). The barrier makes such a race visible as a failure instead of hiding it. That is intended, but it may surface real bugs.
