---
id: TCK-0135
title: Field-level merge driver installed by ticket init
status: backlog
theme: agent-integration
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T16:17:52Z
closed:
status_changed: 2026-11-13T07:28:26Z
history:
- backlog@2026-11-13T07:28:26Z
revision: 388b97c08611d9ad
blocks: []
related: []
parent: TCK-0127
---

# Description

An optional convenience on top of the plain-git-mergeable layout. The driver must be registered in `.git/config`, which can't be committed, so it can never be required.

- `ticket init`, also when re-run in an existing project or a fresh clone, writes `docs/tasks/**/ticket.md merge=ticket` to `.gitattributes` and registers `merge.ticket.driver = ticket merge-file %O %A %B`.
- 3-way per field via `parse_ticket_md`: one-sided changes apply; union for link lists; the description body goes through `git merge-file`. Conflict markers only for a genuine same-field conflict.
- Fallback to `git merge-file` when a side doesn't parse or was written by a newer format; never fail the merge.
