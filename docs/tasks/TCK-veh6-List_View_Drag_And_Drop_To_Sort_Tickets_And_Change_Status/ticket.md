---
id: TCK-veh6

title: 'List view: drag and drop to sort tickets and change status'

status: done
closed: 2026-11-24T23:28:33Z
status_changed: 2026-11-24T23:28:33Z

theme: web-ui

release:

created: 2026-11-24T20:50:58Z

blocks: []

related: [TCK-4ra7, TCK-q1fd]

parent:

rank:
---

# Description

Drag rows in the list view (`/:code/list`) to sort tickets and to change their status, as the board already allows with cards.

Today the list has no drag: it was left out of v1 (TCK-q1fd), so list rows only move through the row menu and the digit keys.

## What
- **Sort:** drag a row up or down inside its status section to change its place in the column. It is the same order as the board's and `ticket list`'s (`card_rank`).
- **Change status:** drag a row into another status section. It takes that status, at the place where it was dropped.

## Proposed behavior
- A line shows where the row will land; the target section is highlighted.
- A folded section (done and canceled start folded) and an empty one accept a drop on their header or body.
- Dropping into done or canceled closes the ticket. Closed sections are ordered by close date, so rows cannot be sorted inside them.
- The list scrolls when the pointer nears its top or bottom edge: the sections are stacked, so the target is often off screen.
- Grouped by theme, a drag changes the place and the status, never the theme (as on the board).
- Escape cancels. A drag never opens the peek or navigates.
- A status change by drag gives the same toasts as any other move: Undo, no spec, open blockers, parent actions.
- Mouse only, as on the board. On touch, the row menu stays the way to move.

Out of scope: dragging several selected rows at once, and dragging between theme groups to change the theme.

## Done when
- Sorting and status changes by drag work in the list and survive a reload; the board shows the same order.
- Folded, empty, closed and theme-grouped sections are covered by Playwright.
- SPEC §7 no longer says the list has no pointer drag (SPEC version bump and CHANGELOG line).

## Where in the code
- `spa/src/components/TicketCard.svelte:199` returns early for the `row` variant: the one line that turns drag off.
- `spa/src/routes/Board.svelte:1025-1135` holds the drag code (ghost, drop slot, `moveTicket` / `reorderTicket`). The list is rendered by the same component (from line 1606) and already passes the drag handlers to its rows, but its sections have no `data-drop`, so nothing accepts a drop.
- No server change expected: the PATCH already takes `status` and `position`.
