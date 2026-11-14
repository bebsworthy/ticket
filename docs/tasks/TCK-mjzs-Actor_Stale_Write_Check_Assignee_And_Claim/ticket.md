---
id: TCK-mjzs
was: TCK-0137

title: 'Actor, stale-write check, assignee and claim'

status: done
closed: 2026-11-14T04:37:38Z
status_changed: 2026-11-14T04:37:38Z

theme: core

release:

created: 2026-11-13T07:28:26Z

blocks: [TCK-23gt, TCK-mawc]

related: []

parent: TCK-cnj4

rank:
---

# Description

There is no coordination between concurrent writers: last-write-wins, no owner, author-blind.

- **Actor:** `TICKET_ACTOR`, else `git config user.name`. Recorded on history entries, comments, question events and creation; mirrored.
- **Stale-write check:** an optional `expect_revision` in update JSON and API PATCH, answering Conflict when stale. The SPA always sends the revision it loaded.
- **Assignee:** an `assignee:` frontmatter field. `ticket next --claim` / `task <ID> claim` sets assignee and `doing` atomically, only when unassigned (one UPDATE; rows-affected verdict; a lost claim exits 1). `unclaim` compares and sets on the assignee.
- This drops "author-blind" from the SPEC non-goals: a SPEC and CHANGELOG change.
