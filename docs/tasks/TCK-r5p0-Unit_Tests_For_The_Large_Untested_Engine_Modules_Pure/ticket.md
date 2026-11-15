---
id: TCK-r5p0

title: 'Unit tests for the large untested engine modules (pure deciders first)'

status: backlog
closed:
status_changed: 2026-11-15T11:35:24Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: []

parent: TCK-k2c1

rank: 7077888
---

# Description

## Problem
Large engine modules have no in-source tests and are reached only via full-sandbox integration suites: `mirror/mod.rs` (2524 lines), `store/tickets.rs` (2223), `task/mod.rs` (1938), `sync/mod.rs` (1859), `sync/resolve.rs` (864), `store/discussion.rs` (818), `mirror/checkout.rs` (621), `mirror/duplicates.rs` (349); `mirror/import.rs` has 4. `project/config.rs`, `registry.rs`, `resolution.rs`, `git_driver.rs` have 0 (indirect via `project.rs`). `task/order.rs:93 parse_order_input` tested only through `board_order_cli.rs`. Concurrency gaps: §10 index-contention retry and ENOLCK proceed-unlocked path only unit-tested in `mirror/git.rs`/`lock.rs`; no concurrent plan-claim race (cf. `claim.rs:314`); hash-id allocation under contention checks `num` uniqueness but not the collision-redraw path (`task_store.rs:166`).

## Fix
Table-driven unit tests for pure deciders first (`import.rs:950 decide_drifted_file` — documented "NO store access and no writes" — R1/R2 cases, `sync/resolve.rs` verdicts incl. `history_verdict`, duplicates detection, `parse_order_input`, config/registry parsing). Then a concurrent plan-claim race test and a forced id-collision redraw test.

## Acceptance
- Each listed module has in-source tests for its pure functions.
- Plan-claim race and id-redraw-under-contention tests exist.
