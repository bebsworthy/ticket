---
id: TCK-0144
title: Keep warning (or refuse) mutations while the backlog is unadopted
status: todo
theme: mirror-sync
release:
created: 2026-11-14T06:02:37Z
modified: 2026-11-14T06:02:39Z
closed:
status_changed: 2026-11-14T06:02:37Z
history:
- todo@2026-11-14T06:02:37Z
revision: 4100e7b1970e4120
blocks: []
related: [TCK-0139]
parent:
---

# Description

Found by ADR 0003 (TCK-0139): on an empty database with an existing task dir, `task new` succeeds, and from then on both automatic adoption and the TCK-0102 unadopted-backlog warning stop — the backlog is silently hidden.

- Refuse mutations (or keep warning) until `ticket sync` adopts the existing dirs; a fresh clone/worktree must not lose its backlog.
