---
id: TCK-f1th
was: TCK-0136

title: Serialize git operations from concurrent processes

status: done
closed: 2026-11-13T20:33:58Z
status_changed: 2026-11-13T20:33:58Z

theme: core

release:

created: 2026-11-13T07:28:26Z

blocks: [TCK-17w7, TCK-7mwg]

related: [TCK-23gt]

parent: TCK-cnj4

rank:
---

# Description

With the worktree redirect, every agent's `git mv` title-renames run against the main checkout's index at the same time (`index.lock` contention, surprise staged renames).

- Take an advisory lock file in `.ticket/` around every git subprocess and the mirror write batch.
- Drop `git mv`: directory renames become plain renames, recorded by git's rename detection at commit time, so agents never touch the main checkout's index.
- Waiters wait indefinitely with a periodic notice naming the holder; the server try-acquires with a bounded wait.
- Keep the worktree redirect; a per-worktree database is evaluated in TCK-23gt.
