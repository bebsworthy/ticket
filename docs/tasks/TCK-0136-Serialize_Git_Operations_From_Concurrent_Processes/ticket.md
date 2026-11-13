---
id: TCK-0136
title: Serialize git operations from concurrent processes
status: backlog
theme: core
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T10:43:16Z
closed:
status_changed: 2026-11-13T07:28:26Z
history:
- backlog@2026-11-13T07:28:26Z
revision: ad47458c6af94ad3
blocks: [TCK-0134]
related: []
parent: TCK-0127
---

# Description

With the worktree redirect, every agent's `git mv` title-renames run against the main checkout's index at the same time (`index.lock` contention, surprise staged renames).

- Take an advisory lock file in `.ticket/` around every git subprocess and the mirror write batch.
- Retry on `index.lock` with a bounded backoff; report clearly when it times out.
- Re-evaluate the worktree redirect once the layout tickets land: consider writing the mirror into the worktree's own tree so ticket changes ride the agent's branch.
