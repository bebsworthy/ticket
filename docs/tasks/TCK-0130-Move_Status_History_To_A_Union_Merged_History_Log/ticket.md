---
id: TCK-0130
title: Move status history to a union-merged history.log
status: backlog
theme: mirror-sync
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T16:17:52Z
closed:
status_changed: 2026-11-13T07:28:26Z
history:
- backlog@2026-11-13T07:28:26Z
revision: 4d0591e25923db72
blocks: [TCK-0134, TCK-0135, TCK-0137]
related: []
parent: TCK-0127
---

# Description

Both sides appending to the `history:` frontmatter list conflict in git.

- Move the status history to `<ID>-<slug>/history.log`: one `status@timestamp` line per entry, sorted, deduplicated on import.
- `ticket init` writes `docs/tasks/**/history.log merge=union` into the committed `.gitattributes`. This is built into git: no driver and no per-clone config.
- Import folds the union-merged file (sort, dedupe, last entry ⇒ status/status_changed_at); a mismatch with `status:` stays a conflict.
