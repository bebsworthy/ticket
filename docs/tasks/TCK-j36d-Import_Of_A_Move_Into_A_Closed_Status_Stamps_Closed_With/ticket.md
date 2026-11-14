---
id: TCK-j36d
was: TCK-0140

title: 'Import of a move into a closed status stamps closed: with import time'

status: done
closed: 2026-11-14T21:58:34Z
status_changed: 2026-11-14T21:58:34Z

theme: mirror-sync

release:

created: 2026-11-13T23:03:11Z

blocks: []

related: [TCK-sdzx]

parent:

rank:
---

# Description

Found while implementing TCK-sdzx: when import applies a status move into a closed status (done/canceled) from a hand-edited or git-merged ticket.md, `closed:` is set to the import time instead of the time recorded in the file. Two clones importing the same move end up with different `closed:` bytes and a spurious git diff.

- Import should take `closed_at` from the file (the `closed:` line if present, else the closing history entry), not now().
- Add a two-clone test moving the same ticket to done (tests/history_log.rs currently moves to backlog to dodge this).
