---
id: TCK-0145

title: ticket init should git-ignore the database

status: todo
closed:
status_changed: 2026-11-14T06:02:37Z

theme: mirror-sync

release:

created: 2026-11-14T06:02:37Z

blocks: []

related: [TCK-0139]

parent:

rank: 9568256
---

# Description

Found by ADR 0003 (TCK-0139): a fresh `ticket init` leaves `?? .ticket/` in `git status`; the DB is per-checkout and must never be committed.

- `ticket init` adds `.ticket/` (or the DB files) to an ignore file (e.g. `.ticket/.gitignore` with `*`), idempotently, like the gitattributes managed block.
