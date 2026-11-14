---
id: TCK-an1q
was: TCK-0133

title: Per-ticket board rank instead of shared _board.md

status: done
closed: 2026-11-13T23:33:17Z
status_changed: 2026-11-13T23:33:17Z

theme: mirror-sync

release:

created: 2026-11-13T07:28:26Z

blocks: [TCK-23gt, TCK-9rzk]

related: []

parent: TCK-cnj4

rank:
---

# Description

The single `_board.md` is rewritten by any card drag, so it conflicts on almost every merge, and its last-write-wins policy drops one side's order.

- Mirror `card_rank` as a `rank:` frontmatter line per ticket, still excluded from `revision`. The fixed-width lexicographic keys already allow inserting between.
- Retire `_board.md` import; keep it as a generated read-only view or drop it.
- Order then only conflicts when both sides move the same card.
