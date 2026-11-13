---
id: TCK-0136
title: Serialize git operations from concurrent processes
status: backlog
theme: core
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T16:17:53Z
closed:
status_changed: 2026-11-13T07:28:26Z
history:
- backlog@2026-11-13T07:28:26Z
revision: 66eb9f1f509b11f5
blocks: [TCK-0128, TCK-0134]
related: [TCK-0139]
parent: TCK-0127
---

# Description

With the worktree redirect, every agent's `git mv` title-renames run against the main checkout's index at the same time (`index.lock` contention, surprise staged renames).

- Take an advisory lock file in `.ticket/` around every git subprocess and the mirror write batch.
- Drop `git mv`: directory renames become plain renames, recorded by git's rename detection at commit time, so agents never touch the main checkout's index.
- Waiters wait indefinitely with a periodic notice naming the holder; the server try-acquires with a bounded wait.
- Keep the worktree redirect; a per-worktree database is evaluated in TCK-0139.
