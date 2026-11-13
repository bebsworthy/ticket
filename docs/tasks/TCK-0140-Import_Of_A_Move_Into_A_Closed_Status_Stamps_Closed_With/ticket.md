---
id: TCK-0140
title: 'Import of a move into a closed status stamps closed: with import time'
status: todo
theme: mirror-sync
release:
created: 2026-11-13T23:03:11Z
modified: 2026-11-13T23:03:25Z
closed:
status_changed: 2026-11-13T23:03:11Z
history:
- todo@2026-11-13T23:03:11Z
revision: 4ed2d37b65dc1fbd
blocks: []
related: [TCK-0130]
parent:
---

# Description

Found while implementing TCK-0130: when import applies a status move into a closed status (done/canceled) from a hand-edited or git-merged ticket.md, `closed:` is set to the import time instead of the time recorded in the file. Two clones importing the same move end up with different `closed:` bytes and a spurious git diff.

- Import should take `closed_at` from the file (the `closed:` line if present, else the closing history entry), not now().
- Add a two-clone test moving the same ticket to done (tests/history_log.rs currently moves to backlog to dodge this).
