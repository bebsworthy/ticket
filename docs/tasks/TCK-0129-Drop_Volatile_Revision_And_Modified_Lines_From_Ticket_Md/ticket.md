---
id: TCK-0129
title: Drop volatile revision and modified lines from ticket.md
status: backlog
theme: mirror-sync
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T16:17:53Z
closed:
status_changed: 2026-11-13T07:28:26Z
history:
- backlog@2026-11-13T07:28:26Z
revision: 0d3d12990157834a
blocks: [TCK-0130, TCK-0133, TCK-0135]
related: []
parent: TCK-0127
---

# Description

Every write rewrites the adjacent `revision:` and `modified:` frontmatter lines, so two clones editing different fields of one ticket always produce a git conflict.

- Remove `revision:`; it is recomputable from content.
- Remove `modified:` from the file; keep `modified_at` in the DB. Adoption derives it as max(created, closed, status_changed, last history entry, legacy `modified:`), never from file times (a checkout sets every mtime to now).
- Separate independently changing frontmatter fields with blank lines, so plain git merges edits to different fields.
- Import and adoption must accept old files that still carry the lines.
- Mirror-layout change only: CLI markdown is unchanged, so no golden or `MD_FMT_VERSION` move.
