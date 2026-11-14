---
id: TCK-0130

title: Move status history to a union-merged history.log

status: done
closed: 2026-11-13T23:03:11Z
status_changed: 2026-11-13T23:03:11Z

theme: mirror-sync

release:

created: 2026-11-13T07:28:26Z

blocks: [TCK-0134, TCK-0135, TCK-0137]

related: [TCK-0140]

parent: TCK-0127

rank:
---

# Description

Both sides appending to the `history:` frontmatter list conflict in git.

- Move the status history to `<ID>-<slug>/history.log`: one `status@timestamp` line per entry, sorted, deduplicated on import.
- `ticket init` writes `docs/tasks/**/history.log merge=union` into the committed `.gitattributes`. This is built into git: no driver and no per-clone config.
- Import folds the union-merged file (sort, dedupe, last entry ⇒ status/status_changed_at); a mismatch with `status:` stays a conflict.
