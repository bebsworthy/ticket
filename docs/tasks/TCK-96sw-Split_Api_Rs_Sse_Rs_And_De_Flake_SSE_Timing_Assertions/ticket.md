---
id: TCK-96sw

title: Split api.rs / sse.rs and de-flake SSE timing assertions

status: backlog
closed:
status_changed: 2026-11-15T11:35:24Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: [TCK-18yy]

parent: TCK-k2c1

rank: 6553600
---

# Description

## Problem
- `tests/api.rs` (2457 lines, 21 tests) and `tests/sse.rs` (2603 lines) are monoliths. Helpers duplicated: id-learning `request`/`run_cli` wrappers in `api.rs:43-105`, `sse.rs:57-118`, `parity.rs:41-120`; `send_sigterm`/`wait_within` in `serve.rs:251-273` and `sse.rs:649-675`; `Serve`/`spawn_serve`/`Reply`/`http_get` redefined in `serve.rs:28-224` and `spa_serve.rs:29-170`; `sse.rs:141` re-implements `common::api::api_server_with_env`.
- Wall-clock latency asserted on a loaded runner: `sse.rs:290,856,867` require < 1 s for a CLI subprocess write to surface during parallel `cargo test` (debug binary). Absence proven by fixed windows: `next_frame(600–800ms).is_none()` (`sse.rs:761,1030,1307…`) passes vacuously if a duplicate arrives late. Related flake: TCK-18yy.
- Six near-identical "external X reaches connected views" tests (`sse.rs:1960-2255`).

## Fix
- `common/sse.rs` (SseClient/Frame/parse_frame from `sse.rs:354-648`), `common/api.rs::LearningClient`, one `common/serve.rs`.
- Split: `api_tasks`, `api_discussion`, `api_relations`, `api_sync`, `api_routing`; `sse_contract`, `sse_external`, `sse_resume`, `sse_git`.
- Replace absence windows with a sentinel write and assert the sentinel is the *next* frame. Move latency budgets to the perf leg; correctness tests use generous timeouts only.
- Table-drive the external-write tests over `(cli args, event, kind)`.

## Acceptance
- No duplicated helper definitions across server suites.
- No `is_none()`-after-timeout absence checks; no sub-2 s latency asserts outside `perf.rs`.
- SSE suite passes 50× under `stress`/parallel load (and closes TCK-18yy if it reproduces).
