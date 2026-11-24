# Drag and drop in the list view

SPA only. The server already does everything needed: PATCH takes `status` and
`position` (`"top" | "bottom" | {"before"|"after": "<ID>"}`), and
`store/tickets.rs:1823-1855` rejects a position on a closed status and a
target that is not in the target column. No wire, CLI, markdown or storage
change; no golden moves.

Line numbers are as of 884aaac.

## Requirements

### R1. Rows start a drag
Remove the `variant === "row"` return in `TicketCard.svelte:199`. Everything
else of the press stays: mouse only (`isDragPointer`), left button, 5 px
threshold, `[data-no-drag]`, the swallowed click after a drop. Rows of the
unknown-status section can be dragged out, as on the board.

### R2. The row keeps its slot; a copy follows the pointer
The board makes the card itself the ghost (`position: fixed`), which takes it
out of the flow. In stacked one-line rows that would pull every row below up
by one at drag start, under the pointer. So in the list:

- The source row stays in place, dimmed (`dragging` class, opacity 0.4).
- The ghost is `element.cloneNode(true)` appended to `document.body`, with
  `drag-ghost` and an opaque `--tk-surface` background. Strip
  `data-testid` and `data-id` (locators must not match twice) and remove
  `.menu-slot` (duplicate ids); set `inert` and `aria-hidden`. Keep
  `data-drag-ghost`, the e2e hook.
- It is short (dot, id and title, 320 px) and sits 12 px below and to the
  right of the pointer, kept inside the window's right edge. Corrected: this
  said the row's width, at the grab point. Such a copy covers the line and
  the header of R5 entirely.
- Position and width go inline, for the reason recorded at `Board.svelte:1060`
  (TCK-0039).
- The clone is removed on drop, Escape, `pointercancel` and when Board
  unmounts. Board's lanes keep their ghost unchanged.

### R3. Drop targets
Each canonical section (`.lgroup`) gets `data-drop={status}`. The
unknown-status section gets none. The space below the last section is not a
target.

| pointer over | place |
| --- | --- |
| top half of a row | before that row |
| bottom half of a row | before the next row of the section (or of the theme group); the last one: after that row |
| header of an unfolded open section with rows | before its first row |
| header of a folded open section | append |
| an empty open section (header or "No tickets") | append |
| anywhere in done or canceled, folded or not | close, no place |
| the source row itself, or a slot that leaves it where it is | nothing |
| anywhere in the closed section the row is already in | nothing |

- "Next row" and "first row" skip the source row.
- "Nothing" sends no PATCH. The server's midpoint would otherwise write a new
  rank, and so a `rank:` line in `ticket.md`, for a drag that changed nothing.
- The last row sends `{"after": id}`, not `"bottom"`. Under a filter `"bottom"`
  would put the ticket below rows that are hidden. The optimistic slot is the
  visible tail (`orderBefore` null), which is right with and without a filter
  or grouping.
- A drop never unfolds a section.

### R4. Grouped by theme
A drag never changes the theme, and rows of other groups say nothing about
where the ticket will show. So a place is taken only from rows of the dragged
ticket's own group (`theme ?? ""`):

- Over another group's row or sub-label, in the same status: nothing. In
  another status: append.
- The header of an unfolded section: before the first row of the own group in
  that section, or append when it has none.
- The sub-label of the own group counts as the header.
- The list's groups are flat siblings (`.lsub` between rows), so a plain
  `nextElementSibling` walk would cross into the next group and take a place
  from it. Resolve from `col.groups`, not from the DOM.

### R5. What the user sees
- A 2 px accent line on the edge where the row will land: a `::before` /
  `::after` on the row, from a new `dropEdge: "before" | "after" | null` prop
  (`.card` is already `position: relative`; no layout shift). Rows of a closed
  section never show it.
- The target section's header gets the `drop-target` look whenever the drop
  would do something.
- No line and no highlight when the drop would do nothing.

### R6. Scrolling
- While a drag is live and the pointer is within 40 px of the top or bottom
  edge of `.list`, scroll it on `requestAnimationFrame`, faster nearer the
  edge, up to about 16 px a frame. Stop on drop, cancel and unmount.
- The target is recomputed after each such scroll and on the list's own
  `scroll` event (the wheel works mid-drag), from the last pointer position:
  the pointer itself does not move.
- Section headers are sticky, so the edge zone is measured from the list's
  box, not from the header.

### R7. Drop
- The list passes through `moveTicket` and `reorderTicket`, so toasts (Undo,
  no spec, open blockers, parent actions, reason), the revision check, the
  stale-response guard and the 409 panel come with them.
- Compare against the ticket's effective status at drop time
  (`effectiveStatus`), not `drag.from`: an agent may have moved it during the
  drag. The list asks again what is under the pointer whenever its rows
  change, so the drop is always what the line shows. A target row that has
  left the section by then: append; in the ticket's own status: nothing (an
  append would send it to the bottom).
- A failed PATCH snaps the row back with the error toast, as today.
- A picked row (bulk selection) moves alone.
- Undo of a status change appends to the old column, as on the board.

### R8. Two board defects in the shared code
Found by reading; the list would hit both. Reproduce each with a failing test
first, then fix both in the shared functions:

1. **Closed lanes.** `onDragEnd` sends `position` for a drop on a card of an
   expanded done/canceled lane, and for a drop inside the same closed lane;
   the server refuses both ("position is meaningless for a Closed status").
   Never send a position to a closed status; the same closed lane is a no-op.
2. **Escape.** Board's keydown handler (line 1355) does not check `drag`, so
   Escape during a drag also closes the peek or clears the selection. During
   a drag Escape only cancels the drag (caught on the window, before anything
   else hears it).

## Design

- **`spa/src/lib/listDrag.ts` (new, pure).**
  - `listDropTarget(hit, ticket, sections, folded)` returns
    `{ status, place } | null` (grouped is `groups !== null` of the section). `hit` is
    `{ status, rowId: string | null, half: "top" | "bottom", zone: "header" | "row" | "other" }`,
    `place` is `{ before: id } | { after: id } | null` (null: append or close).
  - `edgeScroll(y, top, bottom)` returns the signed pixels per frame.
- **`Board.svelte`.**
  - `DragState` gains `place` and `ghost: HTMLElement` (the card itself on the
    board, the clone in the list). The lanes' hit test keeps its code.
  - `onDragMove` branches on `view`. The list branch reads `elementFromPoint`,
    builds `hit` and calls `listDropTarget`.
  - `moveTicket` and `reorderTicket` take a `place` instead of a `before`.
    Callers that pass no place are unchanged.
  - One `endDrag()` does the cleanup for drop, cancel and unmount.
- **`TicketCard.svelte`.** `dropEdge`, `dragging`, and the row drag. Update the
  comments that say rows never drag (lines 131-133 and 199). The row cursor
  stays as it is.

## Docs
- SPEC §7: replace "The list has no pointer drag; status changes ride the row
  menu and the digit keys." Bump the SPEC version, add its changelog entry.
- CHANGELOG line. README line 175: "Board and list (drag or keyboard …)".
- ARCHITECTURE: name `lib/listDrag.ts` in the SPA module table.

## Tests

**Unit, `spa/tests/listDrag.test.ts`:** one case per row of the R3 table; own
slot and neighbors of the own slot give null; R4 (own group, other group in
the same and in another status, no own group in the target); `edgeScroll`
(outside, at and beyond the edge).

**Component, `spa/tests/board.test.ts`** (stub `elementFromPoint`, as the
existing drag test does): a list drag leaves the row in place and adds one
clone; Escape removes it, sends nothing and keeps the peek and selection
(R8.2, both views); unmounting mid-drag leaves no clone; a touch press never
drags; a closed target sends `status` alone (R8.1, both views); a same-slot
drop sends nothing.

**Playwright, `spa/e2e/list-drag.spec.ts` (new, own project):**
- sort within todo, reload, then the board and `ticket list` show the same order
- todo to doing between two rows: status and place, with Undo
- drop on a folded done header closes the ticket; drop on an empty section
- last place under a theme filter: directly after the last visible row, above
  the hidden ones (check with `ticket order todo get`)
- grouped by theme: theme unchanged, no line over another group
- the pointer held near the bottom edge scrolls the list
- a drag opens no peek and changes no URL; with the peek open (split view) a
  drag still works

The existing `board.spec.ts` drag tests pass unchanged.

## Gates
`just check`, `cargo test --features embeddings`, `just e2e`; initial JS
≤ 300 KB gzip. No new dependency.

## Out of scope
Dragging a selection of rows, changing the theme by drag, touch drag, unfolding
a section by hovering, and `{"after"}` for the board's lanes (they keep
`"bottom"`).
