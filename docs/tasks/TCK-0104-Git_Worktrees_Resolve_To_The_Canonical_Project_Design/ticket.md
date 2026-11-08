---
id: TCK-0104
title: 'Git worktrees resolve to the canonical project (design)'
status: done
theme: core
release:
created: 2026-10-22T19:32:45Z
modified: 2026-10-23T04:31:06Z
closed: 2026-10-23T04:31:06Z
status_changed: 2026-10-23T04:31:06Z
history:
- todo@2026-10-22T19:32:45Z
- done@2026-10-23T04:31:06Z
revision: fe0d1a35cbaa32f3
blocks: []
related: [TCK-0102, TCK-0103]
parent:
---

# Description

Decide and implement how `ticket` behaves inside a linked git worktree. Today each worktree silently becomes its own project: walk-up finds the worktree's committed `.ticket/config.toml`, and `Store::open` creates an empty per-worktree DB (the DB is gitignored). Everything DB-only diverges from main.

## Observed (hermetic KITE repro)

- `ticket list` in a fresh worktree: 0 rows, exit 0, no hint to `ticket sync`.
- Comments, questions, asset metadata, board history are DB-only (SPEC §5.2) → never shared between worktree and main. An agent's `question add` in a worktree lands in a DB the web UI never shows.
- The worktree cannot be registered: `ticket init KITE` / `ticket project register .` fail ("shortcode already registered to another path"), so `ticket serve` (registry-driven, `server/mod.rs:160`) can't see it.
- `--project KITE` from a worktree already reads/writes the **main** checkout via the registry.
- Parallel worktrees allocate colliding ids (see the duplicate-id sync ticket).
- Nested worktrees (Claude desktop puts them under `.claude/worktrees/`, inside the main checkout): if the worktree lacks `.ticket/config.toml`, walk-up crosses the git boundary and mutations write into the main checkout's mirror. Committed config masks this today.

## Proposal (recommended)

Detect a linked worktree (`git rev-parse --git-dir` ≠ `--git-common-dir`, or `.git` is a file with a `gitdir:` line — prefer a file read over spawning git on the hot path), locate the main worktree, and if a registered project with the same shortcode lives there, **resolve to it**. Tickets live on the main checkout; worktrees are code-only. This matches the repo's own practice (ticket state lands as separate `chore(tasks)` commits) and fixes divergence, invisible questions, registration, and id collisions in one move.

Open points to settle:
- Mirror writes land in the main checkout's working tree, not the branch — confirm that's the desired contract and document it (SPEC §5.3 resolution order gains a step).
- Escape hatch for users who *want* per-branch tickets (config flag? `--project` already forces explicit resolution).
- What happens when the main worktree has no registered project / different shortcode → fall back to today's behaviour with a warning.
- Walk-up should stop at a git worktree root boundary (never adopt a parent checkout's `.ticket/` across a `.git` file/dir).
- Message for agents: surface "resolved via worktree → <path>" in `--json` resolution details.

## Alternative considered

Per-worktree DBs made safe (bootstrap adoption + hash-based or shared-counter ids, as beads did when it moved to hash ids). Rejected as the default: comments/questions/assets still split per checkout and the web UI stays blind. Note that moving `ticket.db` into `git rev-parse --git-common-dir` is NOT viable as-is: `mirror_state` hashes are per checkout, and checkouts on different branches hold different mirror bytes.

## Done

SPEC §5.3 + CHANGELOG updated in the same commit; resolution tests covering sibling worktree, nested worktree, worktree with unregistered main, and `--project` override; `scripts/e2e-loop.sh` green.
