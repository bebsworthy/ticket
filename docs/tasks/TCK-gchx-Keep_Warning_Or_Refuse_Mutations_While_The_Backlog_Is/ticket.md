---
id: TCK-gchx
was: TCK-0144

title: Keep warning (or refuse) mutations while the backlog is unadopted

status: done
closed: 2026-11-14T20:21:20Z
status_changed: 2026-11-14T20:21:20Z

theme: mirror-sync

release:

created: 2026-11-14T06:02:37Z

blocks: []

related: [TCK-23gt]

parent:

rank:
---

# Description

Found by ADR 0003 (TCK-23gt): on an empty database with an existing task dir, `task new` succeeds, and from then on both automatic adoption and the TCK-1pj7 unadopted-backlog warning stop — the backlog is silently hidden.

- Refuse mutations (or keep warning) until `ticket sync` adopts the existing dirs; a fresh clone/worktree must not lose its backlog.
