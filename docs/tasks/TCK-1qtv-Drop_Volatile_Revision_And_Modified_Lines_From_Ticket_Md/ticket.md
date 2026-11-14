---
id: TCK-1qtv
was: TCK-0129

title: Drop volatile revision and modified lines from ticket.md

status: done
closed: 2026-11-13T22:09:12Z
status_changed: 2026-11-13T22:09:12Z

theme: mirror-sync

release:

created: 2026-11-13T07:28:26Z

blocks: [TCK-9rzk, TCK-an1q, TCK-sdzx]

related: []

parent: TCK-cnj4

rank:
---

# Description

Every write rewrites the adjacent `revision:` and `modified:` frontmatter lines, so two clones editing different fields of one ticket always produce a git conflict.

- Remove `revision:`; it is recomputable from content.
- Remove `modified:` from the file; keep `modified_at` in the DB. Adoption derives it as max(created, closed, status_changed, last history entry, legacy `modified:`), never from file times (a checkout sets every mtime to now).
- Separate independently changing frontmatter fields with blank lines, so plain git merges edits to different fields.
- Import and adoption must accept old files that still carry the lines.
- Mirror-layout change only: CLI markdown is unchanged, so no golden or `MD_FMT_VERSION` move.
