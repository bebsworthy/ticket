---
id: TCK-agbz
was: TCK-0050

title: Show priority on board cards

status: done
closed: 2026-08-28T11:09:33Z
status_changed: 2026-08-28T11:09:33Z

theme: web-ui

release:

created: 2026-08-28T09:14:20Z

blocks: []

related: []

parent:

rank:
---

# Description

Priority (TCK-g11v) is the board's default sort, yet the card face carries no priority signal — an urgent card renders identically to one with none (audit F3). The board sorts by urgency and then hides it.

**Fix**: small token-colored priority glyph (or left edge bar) on TicketCard using --tk-priority-*; hidden for "none"; tooltip naming the level.
