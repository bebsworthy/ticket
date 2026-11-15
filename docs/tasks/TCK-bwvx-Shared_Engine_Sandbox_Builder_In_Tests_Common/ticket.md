---
id: TCK-bwvx

title: Shared engine Sandbox builder in tests/common

status: backlog
closed:
status_changed: 2026-11-15T11:35:23Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: [TCK-q9f7]

related: []

parent: TCK-k2c1

rank: 5963776
---

# Description

## Problem
Engine integration suites each define their own setup: 24× `fn sandbox()`, 21× `new_ticket`, 13× `owned_dir`, 6× `git_available`, 6× `commit_all`, 4–5× `clones`/`pull`/`copy_tree`. They've drifted (`status_history.rs:97` lacks the `is_dir()` filter `import.rs:79` and `mirror.rs:177` have). `common/` only holds the golden `Fixture` and `Ids`, plus `#[path = "common/ids.rs"]` / `#![allow(dead_code)]` workarounds.

## Fix
`tests/common/sandbox.rs`: a builder — `Sandbox::new().code("TST").git(true).clones(2).build()` — with `new_ticket`, `commit_all`, `pull`, `clone`, `copy_tree`, `require_git!` in one place. Migrate suites; delete private copies. Coordinate with the CLI harness ticket (same world type ideally).

## Acceptance
- No private copies of the helpers listed above remain in `tests/*.rs`.
- No `#[path = "common/…"]` hacks.
- `just check` green; test count unchanged.
