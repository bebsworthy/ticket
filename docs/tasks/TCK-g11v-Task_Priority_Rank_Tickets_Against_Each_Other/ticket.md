---
id: TCK-g11v
was: TCK-0041

title: 'Task priority — rank tickets against each other'

status: done
closed: 2026-08-27T19:55:42Z
status_changed: 2026-08-27T19:55:42Z

theme: core

release:

created: 2026-08-27T18:57:10Z

blocks: []

related: []

parent:

rank:
---

# Description

Tasks have no importance dimension: every ordering in the product — board
columns, `ticket list`, the API feed — is creation order (`num`). Status is
progress, not priority; themes and releases group, they don't rank.

Direction: a `priority` enum field on tickets (default none) flowing the
same path every existing field takes — SQLite (append-only migration) →
mirror frontmatter (`priority:`) → API → SPA (card chip, detail editor,
board sort by priority-then-num).

Out of scope for v1: manual drag-to-reorder within columns (fractional
rank). Layer that later only if the enum feels too coarse in practice.
