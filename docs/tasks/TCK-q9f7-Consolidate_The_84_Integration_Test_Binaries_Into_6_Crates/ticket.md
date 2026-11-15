---
id: TCK-q9f7

title: 'Consolidate the 84 integration-test binaries into ~6 crates'

status: backlog
closed:
status_changed: 2026-11-15T11:35:24Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: []

parent: TCK-k2c1

rank: 7012352
---

# Description

## Problem
Each file in `crates/ticket/tests/` is its own binary linking the whole lib (~27–36 MB each), so every `cargo test` relinks 84 times; `target/debug/deps` is ~9 GB. Naming is inconsistent (`*_store.rs` vs bare `store.rs`, `parents.rs`, `plan.rs`; binary-driven `checkout.rs`/`merge_driver.rs` among engine suites).

## Fix
`tests/engine/main.rs`, `tests/cli/main.rs`, `tests/api/main.rs`, `tests/golden/main.rs`, `tests/fuzz/main.rs`, `tests/perf/main.rs`, each `mod <area>;`. One naming scheme (`engine/<module>.rs`, `cli/<command>.rs`). Update ARCHITECTURE §6 and DEVELOPMENT.md test commands (e.g. `cargo test --test engine sync::`). Mind tests that rely on process-global state (env vars, cwd) — they need serialization once they share a process.

## Acceptance
- ≤ 8 integration-test binaries.
- Same test count passes; `cargo test` incremental relink time measured before/after and lower.
