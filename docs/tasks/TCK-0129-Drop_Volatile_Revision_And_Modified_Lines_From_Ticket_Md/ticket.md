---
id: TCK-0129
title: Drop volatile revision and modified lines from ticket.md
status: backlog
theme: mirror-sync
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T10:43:29Z
closed:
status_changed: 2026-11-13T07:28:26Z
history:
- backlog@2026-11-13T07:28:26Z
revision: a09ddf57f4493a19
blocks: [TCK-0135]
related: []
parent: TCK-0127
---

# Description

Every write rewrites the adjacent `revision:` and `modified:` frontmatter lines, so two clones editing different fields of one ticket always produce a git conflict.

- Remove `revision:`; it is recomputable from content.
- Remove `modified:` from the file; keep `modified_at` in the DB, derived on import or adoption from `history:` and the file times.
- Import and adoption must accept old files that still carry the lines.
- Format contract change: goldens plus `MD_FMT_VERSION`.
