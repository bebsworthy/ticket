---
id: TCK-y4x8
was: TCK-0058

title: Multi-select and bulk actions on the board

status: done
closed: 2026-08-28T16:59:56Z
status_changed: 2026-08-28T16:59:56Z

theme: web-ui

release:

created: 2026-08-28T09:14:37Z

blocks: []

related: [TCK-adk5]

parent:

rank:
---

# Description

Single-select world: one card cursor, no x multi-select, no shift-range, no bulk move/priority (audit F12; SYNTHESIS J7) — painful as projects grow past a screenful.

**Add**: x toggles selection, shift-range on j/k, bulk status/priority via palette or toolbar; undo rides the existing toast+revert pattern with batched revert.
