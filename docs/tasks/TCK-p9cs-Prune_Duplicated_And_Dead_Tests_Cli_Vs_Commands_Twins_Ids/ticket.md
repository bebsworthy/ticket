---
id: TCK-p9cs

title: 'Prune duplicated and dead tests (_cli vs _commands twins, ids, status suites)'

status: backlog
closed:
status_changed: 2026-11-15T11:35:23Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank: 6291456
---

# Description

## Problem
Same scenario tested at two levels, byte-for-byte:
- comments `comments_cli.rs:228/675/718` vs `comments_commands.rs:175/549/595`
- task `task_cli.rs:417/442/515` vs `task_commands.rs:320/473/569/617`; patch errors `task_cli.rs:306-351` vs `task_commands.rs:202-235`
- links `links_cli.rs:126/201/294` vs `links_commands.rs:166/200/262`
- content `content_cli.rs:106/240/289/343` vs `content_commands.rs:136/328/210/275`
- theme `theme_cli.rs:413/449` vs `theme_commands.rs:217/273`; skill double-install/json report in both `skill_cli.rs` and `skill.rs`
Engine duplicates: `tests/ids.rs:26` repeats `src/ids.rs suffix_len_thresholds` (same 7 pairs), plus `canonical_case`/`shapes`/`dir_ids`; `task_store.rs:79` overlaps `ids.rs:76` and mixes four properties; `store.rs:321` ⊂ `task_store.rs:166`; `status_changed.rs` and `status_history.rs` walk the same transition list (module docs lines 1-6).
Dead: `envelope.rs:53 not_implemented_stub_shape` tests `TicketError::not_implemented` (`error.rs:88`) which has no caller. `cli_exec.rs:282` ⊂ `:292`; `e2e-loop.sh:283-285` repeats `cli_exec.rs:104`.
Misnamed: `board_order_cli.rs` is in-process (no spawn); `claim.rs` is a binary suite.

## Fix
Document the three tiers (store / `_commands` in-process cores / `_cli` spawned wiring) in ARCHITECTURE §6. Keep byte-level asserts in `_commands`; reduce each `_cli` twin to one wiring test (exit, stream, envelope). Keep one side of the ids tests. Merge the two status suites into one transition table asserting stamp + history + `closed_at`. Split `task_store.rs:79`. Delete `not_implemented` + its test. Rename `board_order_cli.rs`→`board_order_commands.rs`, `claim.rs`→`claim_cli.rs`.

## Acceptance
- No scenario asserted identically at both tiers.
- ARCHITECTURE §6 documents the tiers.
- Suite runtime does not grow; behavior coverage unchanged (no source-module loses its only test).
