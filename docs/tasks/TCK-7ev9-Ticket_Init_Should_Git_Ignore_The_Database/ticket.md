---
id: TCK-7ev9
was: TCK-0145

title: ticket init should git-ignore the database

status: done
closed: 2026-11-14T19:41:37Z
status_changed: 2026-11-14T19:41:37Z

theme: mirror-sync

release:

created: 2026-11-14T06:02:37Z

blocks: []

related: [TCK-23gt]

parent:

rank:
---

# Description

Found by ADR 0003 (TCK-23gt): a fresh `ticket init` leaves `?? .ticket/` in `git status`; the DB is per-checkout and must never be committed.

- `ticket init` adds `.ticket/` (or the DB files) to an ignore file (e.g. `.ticket/.gitignore` with `*`), idempotently, like the gitattributes managed block.
