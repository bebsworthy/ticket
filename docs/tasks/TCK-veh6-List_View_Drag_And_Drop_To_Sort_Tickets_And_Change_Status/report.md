## Result
List rows drag with the mouse: inside a section to sort, into another to
change status. The row keeps its slot, dimmed; a short copy follows the
pointer; a line and the section's header show where it lands. Folded, empty,
closed and theme-grouped sections follow the spec's table, the list scrolls
near its edges, and the drop goes through the board's own move functions
(toasts, Undo, checks). Where a drop lands is pure: `spa/src/lib/listDrag.ts`.

Both board defects of R8 were reproduced by a failing test and fixed in the
shared functions: a closed status never gets a `position`, and Escape during a
drag only cancels it.

No API, CLI, storage or markdown change. SPEC 0.9.76.

## Decisions
### The copy is short and beside the pointer
The spec said a copy of the row's width at the grab point. Screenshots showed
it covers the line and the target header almost completely, so it is dot, id
and title, 320 px, 12 px from the pointer. Undo cost: low. Source: my call

### A target row that is gone, in the ticket's own status: nothing
The spec said append, which there would send the ticket to the bottom of its
column. In another status it appends. Undo cost: low. Source: my call

### The own theme's sub-label counts as the header
The spec named only other themes' sub-labels. A drop on the own one places
before the group's first row. Undo cost: low. Source: my call

### `listDropTarget` has no `grouped` argument
`groups !== null` on the section says the same. Undo cost: low. Source: my call

### Two small fixes in the card's press, which rows now share
After a `pointercancel` the next real click was swallowed. A press whose card
went away before the threshold could still start a drag (in the list: a copy
left on the page). Undo cost: low. Source: my call

## Left out
- The board's lanes still send a same-slot drop, as the spec leaves them.
- At phone width the page scrolls, not the list, so a mouse drag in a narrow
  window does not scroll at the edges (read from the code, not tried).
- Other browsers than Chromium were not tried.
- `asset-embeds.spec.ts` "a comment: composer and edit take the picker and a
  paste" is flaky. It also fails on main without this change (3 of 20 runs,
  8 workers).

## Checked
`just check`, `cargo test --features embeddings` and `just e2e` (344 passed,
4 skipped; the run before hit the flake above). `list-drag.spec.ts` and
`board.spec.ts` with `--repeat-each=30 --workers=8`: 1170 passed. Initial JS
234.1 KB gzip. Screenshots in light and dark: the line, a folded closed
header, an empty section, theme groups, split view with the peek.
