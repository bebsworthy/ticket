---
id: TCK-ztck

title: 'Extend e2e-loop.sh: comments, two-actor claims, plan, search, purge, real two-clone sync'

status: done
closed: 2026-11-15T19:53:04Z
status_changed: 2026-11-15T19:53:04Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified 2026-11-15)

`scripts/e2e-loop.sh` (360 lines, run by `tests/e2e_loop.rs:16` in `cargo test` and CI) has 24 steps:

1. init → task new → spec/desc set → question add;
2. approve/answer over HTTP;
3. resolve → move done;
4. hand-edit + `sync` import;
5. poisoned both-sides conflict → `sync --keep-file`;
6. assets (add/show/list/`search --scope assets`/byte drift/remove);
7. golden tree;
8. `migrate ids` gone;
9. a git leg in **one** repo: checkout pause, then a merge-driver union across two branches.

Measured: **10.6 s wall, about 9 s of it the three `sleep 3`** (`:301,305,345`), which TCK-9zgt removes.

Not covered by the loop (checked by grep):

- **comments:** no `comment` call at all, so no close/reopen and no anchor drift. A desc edit reports `comments: … 1 drifted`, and show then renders `(drifted · @hash)` (probed).
- **actors:** none. The script never sets `TICKET_ACTOR` and never neutralizes git identity for ticket calls; only `G()` (`:290`) does. `e2e_loop.rs:18` runs `sh` with the parent env, and the script unsets only `TICKET_PROJECT` (`:36`). So a developer's `TICKET_ACTOR` leaks into every step.
- **list / next / order / plan:** none.
- **search:** only `--scope assets` (`:213`). There is no plain title/desc/comment search.
- **delete / restore / purge:** none.
- **two clones:** none. The git leg uses branches in one working tree.
- **Correction to the draft:** duplicate-id handling cannot come from a real two-clone flow. Hash ids don't collide in practice, and `duplicate_ids.rs` fabricates the shape on purpose. That item is dropped.

## Scope

**In:** new legs in `scripts/e2e-loop.sh`, plus the hermetic header fix.

**Out:** de-sleeping (TCK-9zgt, which blocks this ticket); duplicate ids (see the correction); SPA and HTTP flows beyond what already exists.

## Design

**Header.** Next to `unset TICKET_PROJECT`, add:

- `unset TICKET_ACTOR TICKET_WORKTREE XDG_CONFIG_HOME`;
- `export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1`;
- a helper `run_as() { a=$1; shift; TICKET_ACTOR=$a "$@"; }`.

TCK-46ek makes `e2e_loop.rs` spawn `sh` through `World::command`. This header keeps manual runs hermetic too.

New legs, each a `step` with `t <code>` exit asserts and `assert_in` markers. Placement: after step 12, on the existing `$PROJ`, using **separate tickets**, so the golden tree (step 13) is only extended by known paths.

1. **Comments.**
   - `comment add --target desc --from L1-C1 --to L1-C6` on a new ticket; capture the `c-…` id from line 1.
   - `comment close` / `reopen`.
   - `desc set` with text that drops the anchor: assert `1 drifted` in the summary, then `(drifted · @` in `task <ID>`.
   - `comment list --json` shows the comment open.
2. **Two actors.**
   - `run_as alice task A claim` → 0, `assignee: alice`.
   - `run_as bob task A claim` → 1, message names alice.
   - `task A claim` with no actor → 1, "no actor identity".
   - `run_as alice task A unclaim` → 0.
3. **Board and plan.**
   - `list` contains A/B/C, and `list --json` row count matches.
   - `order todo set` (stdin), then `next` → the expected id.
   - `plan set` with two streams, `s2` after `s1`.
   - `plan ready` lists `s1`, not `s2`.
   - `run_as alice plan claim s1` → 0; `run_as bob plan claim s1` → 1.
   - `run_as bob next --stream s1 --claim` → claims s1's current ticket.
   - `next --stream s2` → `next: nothing — stream s2 waits on s1`.
4. **Search.**
   - `search "<unique title word>"` → 1 match.
   - A comment-body word finds its ticket.
   - After a soft delete, the same query → 0 matches.
5. **Delete / restore / purge.**
   - `task D delete` → tombstone output, and `deleted:` appears in `ticket.md`.
   - `restore` → the exact prior show output (compare the saved text).
   - `delete --purge --yes-purge` → the directory is gone and `_purged.log` has `purge D`.
   - `sync` → `conflicts: 0`.
6. **Two clones**, inside the existing `command -v git` guard, after the merge-driver leg:
   - `git init --bare origin.git`.
   - **Clone A:** init, two tickets, a question, sync, commit, push.
   - **Clone B:** `git clone`, then `ticket init G2E`. Use **separate `HOME`/`TICKET_REGISTRY`** per clone (`TA()`/`TB()` wrappers, as in `merge_driver.rs:124`). Then `sync` adopts both tickets.
   - **Concurrent work:** A adds a comment and B answers the question (`run_as bob`); both commit. A pushes; B pulls (union merge of `discussion.jsonl`) and pushes; A pulls. Both run `sync`.
   - **Assert:** no `<<<<<<<` anywhere; `sync` exit 0 in both clones; both clones' `--json task <ID> comment list` and `question list` (ids, status, answer) are string-equal; a new `task new` in B shows up in A after a push/pull + `sync`.
7. **Remove** the `migrate ids` step (`:282-285`). TCK-p9cs owns that deletion; whichever ticket lands second drops it.

## Contract impact

None: no CLI, golden, SPEC or CI yaml change, because the loop already runs inside `cargo test`. DEVELOPMENT.md line 64: refresh the one-line description of the walk.

## Acceptance criteria

- Every leg above runs through the real binary, with an exit code asserted on each call.
- The two-clone leg uses real `git clone`/`push`/`pull` against a bare origin, with separate HOME/registry per clone.
- The script passes with `TICKET_ACTOR=intruder` exported in the caller's shell. This proves the header.
- Wall time after TCK-9zgt is **≤ 15 s locally** (hard cap 20 s), measured with `time sh scripts/e2e-loop.sh target/debug/ticket <tmp>`.
- Under CI the git legs fail loudly instead of skipping. That rule comes from TCK-9zgt, and these legs must sit inside that guard.

## Gates

`cargo test --test e2e_loop`, `scripts/e2e-loop.sh` directly, and `just check`.

## Risks / open points

- After a pull, the pre-flight only reads files whose mtime is more than 2 s past generation (CONVENTIONS "Real-git tests sleep"). The legs use explicit `ticket sync` (the deliberate import) after every pull, never rely on a mutation's auto-import, and use 9zgt's mtime helper wherever a mutation must see pulled changes.
- POSIX `sh` only, no bashisms. The env-prefix form `VAR=x cmd` inside a function works in dash and BSD sh.
- The golden tree (step 13) grows. Keep new tickets out of it by giving them their own tickets in a second project (`$WORK/proj2`) if the diff gets noisy.
