---
id: TCK-0134
title: 'Detect checkouts and pulls; stale-import guard'
status: backlog
theme: mirror-sync
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T16:17:52Z
closed:
status_changed: 2026-11-13T07:28:26Z
history:
- backlog@2026-11-13T07:28:26Z
revision: 0c063dee0805e53e
blocks: [TCK-0139]
related: []
parent: TCK-0127
---

# Description

A branch checkout makes old files look like hand edits, and they auto-import over newer DB state. Pulled changes stay invisible until something runs a sync.

- Record git `HEAD` (read from files, no subprocess, like `worktree.rs`) in mirror state. When `HEAD`/`ORIG_HEAD` moved and many files drifted, don't auto-import; warn and require `ticket sync`.
- Stale guard: never import a file whose history is older than the DB's; an explicit flag allows a deliberate rollback.
- On a pull, adopt new directories during the pre-mutation import, not only in `ticket sync`.
- The SSE watcher also watches task-dir mtimes, so the UI sees pulls.
