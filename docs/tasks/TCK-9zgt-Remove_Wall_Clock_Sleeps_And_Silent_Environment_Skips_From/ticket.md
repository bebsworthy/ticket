---
id: TCK-9zgt

title: Remove wall-clock sleeps and silent environment skips from the Rust suites

status: backlog
closed:
status_changed: 2026-11-15T11:35:24Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: [TCK-ztck]

related: []

parent: TCK-k2c1

rank: 6488064
---

# Description

## Problem
~150 s of `sleep` for mtime granularity: `checkout.rs:56` (3 s × 11), `merge_driver.rs:24` (3 s × 20), `discussion_sync.rs:296` and `history_log.rs:243` (2.1 s × 11), `board_rank.rs:231`, `mirror_layout.rs:246` (1.1 s); `scripts/e2e-loop.sh:311,315,345` (`sleep 3` ×3 ≈ most of its 11 s). `clock.rs` has no override hook. `require_git!` (`checkout.rs:45` + 5 files) and `e2e-loop.sh:357` silently pass green when git is missing — even in CI. Constraint tests `store.rs:243-315` assert `is_err()` without checking which error (an unrelated failure passes).

## Fix
- Backdate/forward mtimes with `filetime`/`touch -t` instead of sleeping; add a test clock (env `TICKET_TEST_NOW` honored only in debug builds, or in-process thread-local) where the code compares wall time.
- `require_git!` and the e2e-loop git leg fail when `CI` is set.
- Table-drive `store.rs:238-316` as `(sql, expected_constraint)` and assert the constraint kind (FK vs CHECK vs UNIQUE).

## Acceptance
- `grep -n "sleep(" crates/ticket/tests` returns only justified, commented cases (< 5).
- Full `cargo test` wall time measurably lower (record before/after).
- Missing git in CI fails loudly.
