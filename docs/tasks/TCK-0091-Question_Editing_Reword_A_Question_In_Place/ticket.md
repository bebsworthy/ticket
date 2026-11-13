---
id: TCK-0091
title: 'Question editing — reword a question in place'
status: todo
theme:
release:
created: 2026-09-14T17:42:10Z
modified: 2026-10-29T21:19:53Z
closed:
status_changed: 2026-10-24T16:34:12Z
revision: 0aece528f023ad44
blocks: []
related: [TCK-0106]
---

# Description

Questions are append-only today (`add`/`answer`/`approve`/`resolve` — no edit, no remove). When a question goes out poorly worded, the only fix is `resolve` + re-`add`, which pollutes the question log with a dead entry and splits the discussion across two qids.

Allow editing a question's wording in place so it can be clarified for understanding without polluting the history. Contrast with comments, which already have `edit`/`remove`.
