---
id: TCK-ztck

title: 'Extend e2e-loop.sh: comments, two-actor claims, plan, search, purge, real two-clone sync'

status: backlog
closed:
status_changed: 2026-11-15T11:35:24Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: []

parent: TCK-k2c1

rank: 6881280
---

# Description

## Problem
`scripts/e2e-loop.sh` (run via `tests/e2e_loop.rs` in `cargo test`/CI) walks init → spec/desc → questions over HTTP → resolve → move done → hand-edit auto-import → conflict `sync --keep-file` → assets → golden tree → checkout pause + merge-driver union on two branches of one repo. Missing from the realistic agent/human workflow:
- comment add/close/reopen and anchor drift after a desc edit;
- claim/unclaim between two named actors (`TICKET_ACTOR` / `GIT_CONFIG_GLOBAL` never set for ticket calls — only `G()` at `:290`);
- list / next / plan (set, ready, claim, `next --stream --claim`);
- plain-text search;
- delete / restore / purge;
- a real two-clone flow: `git clone` → both edit → push/pull → `sync` → duplicate-id handling and discussion fold.

## Fix
Add legs for each, asserting exit codes and output markers like the existing steps. Keep total runtime ≲ 20 s (depends on the de-sleep ticket for the mtime waits).

## Acceptance
- Every listed flow exercised through the real binary in the loop; a two-clone leg runs with real `git clone`/push/pull.
