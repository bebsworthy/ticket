---
id: TCK-9rzk
was: TCK-0135

title: Field-level merge driver installed by ticket init

status: done
closed: 2026-11-14T03:28:48Z
status_changed: 2026-11-14T03:28:48Z

theme: agent-integration

release:

created: 2026-11-13T07:28:26Z

blocks: []

related: []

parent: TCK-cnj4

rank:
---

# Description

An optional convenience on top of the plain-git-mergeable layout. The driver must be registered in `.git/config`, which can't be committed, so it can never be required.

- `ticket init`, also when re-run in an existing project or a fresh clone, writes `docs/tasks/**/ticket.md merge=ticket` to `.gitattributes` and registers `merge.ticket.driver = ticket merge-file %O %A %B`.
- 3-way per field via `parse_ticket_md`: one-sided changes apply; union for link lists; the description body goes through `git merge-file`. Conflict markers only for a genuine same-field conflict.
- Fallback to `git merge-file` when a side doesn't parse or was written by a newer format; never fail the merge.
