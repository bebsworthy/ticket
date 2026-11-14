---
id: TCK-0143
title: Stop the generated questions.md from conflicting in git
status: todo
theme: mirror-sync
release:
created: 2026-11-14T06:02:36Z
modified: 2026-11-14T06:02:38Z
closed:
status_changed: 2026-11-14T06:02:36Z
history:
- todo@2026-11-14T06:02:36Z
revision: ae4deeadb8a61db3
blocks: []
related: [TCK-0139]
parent:
---

# Description

Found by ADR 0003 (TCK-0139): `questions.md` is a generated view (TCK-0131) but committed, so contended merges conflict on it (1 conflict with the merge driver, 2 without).

- Either a managed `.gitattributes` rule (keep ours, then regenerate on the next sync) or stop committing the file.
- Two-clone test: both sides change questions → no git conflict, sync regenerates.
