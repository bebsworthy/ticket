---
id: TCK-0103
title: Sync silently drops a ticket when two directories share an id
status: done
theme: mirror-sync
release:
created: 2026-10-22T19:32:32Z
modified: 2026-10-23T04:31:06Z
closed: 2026-10-23T04:31:06Z
status_changed: 2026-10-23T04:31:06Z
history:
- todo@2026-10-22T19:32:32Z
- done@2026-10-23T04:31:06Z
revision: 2851c087b4486428
blocks: []
related: [TCK-0102, TCK-0104]
parent:
---

# Description

When two mirror directories carry the same id (e.g. `KITE-0004-FromA/` and `KITE-0004-FromB/`), `ticket sync` adopts one, prints a stderr warning, and reports the world **clean with exit 0**. The other ticket becomes permanently invisible — no conflict, no `extra`, nothing an agent watching exit codes would notice.

## How it happens

Per-checkout ID counters (the DB is gitignored) mean two branches/worktrees independently allocate the same next id. Git merges the two differently-slugged directories without any conflict.

## Repro (hermetic, KITE)

1. Main: init KITE, 3 tickets, commit. `git worktree add ../wtA -b a`, `git worktree add ../wtB -b b`.
2. In each worktree: `ticket sync` (adopt), then `ticket task new FromA` / `FromB` → both get **KITE-0004**. Commit each.
3. Main: `git merge a && git merge b` → `docs/tasks/` has both `KITE-0004-FromA` and `KITE-0004-FromB`.
4. `ticket sync` → `warning: multiple mirror directories for KITE-0004 found (…); using KITE-0004-FromA — remove the stale one` · `adopted: 1` · `conflicts: 0 · missing: 0 · extra: 0` · exit 0. `ticket list` shows only FromA.

## Expected

Duplicate-id directories are an attention state: sync reports them as a conflict (exit 2) naming both paths, and never treats either as "stale" without a human decision. A resolution path is needed — e.g. `ticket sync --renumber <path>` re-allocates a fresh id for one directory (rewrites its frontmatter `id`, renames the dir, rewrites links that pointed at it on that side if determinable), or at minimum `--keep-file`/`--keep-db` semantics extended to pick one.

## Notes

- The warning comes from the multi-directory branch in the mirror locate path (`mirror/mod.rs`, `locate_ticket`/`locate_tickets` fallback).
- Preventing the collision in the first place is a design question tracked separately (worktree → canonical project resolution, or non-sequential ids); this ticket is only about never losing a ticket silently when it does happen.
- Touches sync/mirror behavior → `scripts/e2e-loop.sh` must stay green.
