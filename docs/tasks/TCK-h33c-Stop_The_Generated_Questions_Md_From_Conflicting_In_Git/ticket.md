---
id: TCK-h33c
was: TCK-0143

title: Stop the generated questions.md from conflicting in git

status: done
closed: 2026-11-14T23:22:59Z
status_changed: 2026-11-14T23:22:59Z

theme: mirror-sync

release:

created: 2026-11-14T06:02:36Z

blocks: [TCK-97av]

related: [TCK-23gt]

parent:

rank:
---

# Description

Found by ADR 0003 (TCK-23gt): `questions.md` is a generated view (TCK-qwtq) but committed, so contended merges conflict on it (1 conflict with the merge driver, 2 without).

- Either a managed `.gitattributes` rule (keep ours, then regenerate on the next sync) or stop committing the file.
- Two-clone test: both sides change questions → no git conflict, sync regenerates.
