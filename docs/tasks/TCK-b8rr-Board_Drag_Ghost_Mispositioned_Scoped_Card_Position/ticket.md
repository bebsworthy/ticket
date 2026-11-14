---
id: TCK-b8rr
was: TCK-0039

title: 'Board drag ghost mispositioned — scoped .card position:relative shadows .drag-ghost fixed'

status: done
closed: 2026-08-27T18:33:11Z
status_changed: 2026-08-27T18:33:11Z

theme:

release:

created: 2026-08-27T18:25:04Z

blocks: []

related: []

parent:

rank:
---

# Description

Dragging a board card shows a ghost offset from the pointer and clipped at the column edge.

Root cause: Board's `:global(.drag-ghost) { position: fixed }` (specificity 0-1-0) is beaten by TicketCard's scoped `.card.svelte-x { position: relative }` (0-2-0), so the inline `left/top` act as flow-relative offsets.

Fix: Board applies `position: fixed` + explicit width inline on drag start (inline beats any scoped rule) and clears all imperative inline styles on drag end (also fixes latent leftover `left/top` displacement after drop). Regression e2e: ghost follows pointer with computed position fixed; dropped card has no leftover inline styles.
