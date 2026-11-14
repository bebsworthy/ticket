---
id: TCK-0145
title: ticket init should git-ignore the database
status: todo
theme: mirror-sync
release:
created: 2026-11-14T06:02:37Z
modified: 2026-11-14T06:02:39Z
closed:
status_changed: 2026-11-14T06:02:37Z
history:
- todo@2026-11-14T06:02:37Z
revision: f52b75dcfffdd0cf
blocks: []
related: [TCK-0139]
parent:
---

# Description

Found by ADR 0003 (TCK-0139): a fresh `ticket init` leaves `?? .ticket/` in `git status`; the DB is per-checkout and must never be committed.

- `ticket init` adds `.ticket/` (or the DB files) to an ignore file (e.g. `.ticket/.gitignore` with `*`), idempotently, like the gitattributes managed block.
