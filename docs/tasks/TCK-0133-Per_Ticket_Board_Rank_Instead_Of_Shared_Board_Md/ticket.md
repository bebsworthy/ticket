---
id: TCK-0133
title: Per-ticket board rank instead of shared _board.md
status: done
theme: mirror-sync
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T23:33:17Z
closed: 2026-11-13T23:33:17Z
status_changed: 2026-11-13T23:33:17Z
history:
- backlog@2026-11-13T07:28:26Z
- doing@2026-11-13T23:03:37Z
- done@2026-11-13T23:33:17Z
revision: 4ba4945de0287aa1
blocks: [TCK-0135, TCK-0139]
related: []
parent: TCK-0127
---

# Description

The single `_board.md` is rewritten by any card drag, so it conflicts on almost every merge, and its last-write-wins policy drops one side's order.

- Mirror `card_rank` as a `rank:` frontmatter line per ticket, still excluded from `revision`. The fixed-width lexicographic keys already allow inserting between.
- Retire `_board.md` import; keep it as a generated read-only view or drop it.
- Order then only conflicts when both sides move the same card.
