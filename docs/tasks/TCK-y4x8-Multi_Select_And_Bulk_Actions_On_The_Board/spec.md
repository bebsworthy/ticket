## Goal

Extend the board's j/k cursor into a true multi-select and give it a bulk
action bar. Today one card moves per keystroke (audit F12; SYNTHESIS J7):
triage past a screenful means repeating j + digit forever. After: `x`
sweeps cards into a set, shift-j/k widens it, modifier clicks select from
the pointer, and one keypress/status-select applies a move to every
selected card with a single batched Undo.

## Design

**Selection model** — new pure lib `spa/src/lib/boardSelection.ts`
(unit-tested, immutable):

- `toggle(ids, id)` — set membership flip, input untouched.
- `rangeTo(ordered, anchor, cursor)` — the contiguous slice of the board's
  render order (orderedIds), inclusive, walk order regardless of run
  direction; a null/stale anchor degenerates to the cursor; an unrendered
  cursor yields an empty set.
- `prune(ids, live)` — drop ids the board no longer renders.

Board state: `selectedIds: Set<string>` + `anchorId: string | null` (the
fixed end of the current shift-run). The single cursor `selectedId` keeps
its existing behavior and its `boardCommands.selectedId` mirror (TCK-57094r)
untouched.

**Keys** (inside the existing `onBoardKeydown`; shift is not filtered, as
today):

- `x` — toggle the cursor card; ADDING advances the cursor by one (triage
  sweep), REMOVING keeps it put.
- `shift-j` / `shift-k` — move the cursor AND union the walked range into
  the set; the anchor is the run's start (the cursor when shift was first
  held). `moveSelection` grows an `extend` param. A plain j/k ends the run
  and re-seats the anchor on the new cursor.
- `Escape` — two-stage: clear the set first (anchor with it), then the
  cursor.
- `1..6` (STATUS_ORDER) — with a non-empty set: bulk status for ALL
  selected; otherwise today's single move. Enter is unchanged.
- Pointer: TicketCard gains an optional `onCardSelect(ticket, event)`;
  shift-click = range from the anchor, ctrl/⌘-click = toggle; modifier
  clicks never open the card; plain clicks still open.

**Prune** — the existing cursor-prune effect (TCK-dgbt hook) now also
drops selectedIds entries absent from orderedIds — covering BOTH filter
changes and group collapses — and prunes the anchor to null.

**Bulk runner** — `moveTicket` is refactored into a silent core
`patchTicket(id, patch)` (claimMove seq guard → optimistic status override
→ taskUpdate → applyMoveResponse → 409 conflict panel + invalidate / error
return); moveTicket is the wrapper adding its per-move toast + Undo. The
bulk loop walks the selection in orderedIds order (render order, grouping
included), PATCHes each card silently with a plain merge-patch field
(status / priority / theme / release; null clears theme/release — Detail's
patchMeta precedent), captures each card's from-value, and stops at the
first rejection keeping the unprocessed tail (failed card included)
selected. A 409 counts as updated and does not stop the loop. No bulk
endpoint, no server change.

**Bulk bar** — fixed bottom-LEFT toolbar (`role="toolbar"`,
`aria-label="bulk actions"`, `data-testid="bulk-bar"`, muted
--tk-surface/--tk-border vocabulary, z-index under the toasts), rendered
only while `selectedIds.size > 1`; the count is `aria-live="polite"`.
Controls (data-testids `bulk-status`, `bulk-priority`, `bulk-theme`,
`bulk-release`, `bulk-clear`): one-shot selects over STATUS_ORDER /
PRIORITY_ORDER / the themes cache (with a "no theme" clear option) / the
board's releases (with "no release"), plus a clear button. While running:
controls disable and the bar shows "N / M…". Completion: ONE summary toast
("moved 12 → doing" style) carrying a single batched Undo that replays the
captured from-values in order; the selection clears.

**Docs** — ShortcutHelp board section gains x, shift j/k, ⌘/ctrl-click,
and the esc row becomes the two-stage clear.

## Explicitly out of v1

- Bulk delete (no destructive bulk action).
- A dedicated bulk PATCH endpoint (per-card PATCHes only).
- Multi-card drag (dragging a selection as a group).
- Persisted selections / selection commands in the palette (v1.5's
  `boardCommands.selectedId` consumers are untouched).

## Acceptance criteria

1. x toggles the cursor card into/out of the set; a visible picked mark
   (`.card.picked`) is distinct from the cursor ring (`.card.selected`);
   the bulk bar appears only above one selection.
2. shift-j/k and shift-click extend the set as a contiguous render-order
   range; ctrl/⌘-click toggles; modifier clicks never open the card.
3. Escape clears the set first, then the cursor.
4. Digits 1..6 with a multi-selection fire exactly one PATCH per selected
   card in render order; with an empty set they behave exactly as before.
5. Bulk failures stop the loop at the first rejection; applied cards drop
   out of the selection, the rest stay picked for a retry; a 409 counts as
   updated, surfaces the conflict panel, and does not stop the loop.
6. One summary toast per bulk run with one batched Undo replaying the
   from-values in order.
7. Filter changes AND group collapses prune the set (and the anchor).
8. `just spa`, `just check`, and the Playwright suite pass; vitest covers
   the selection lib, the bulk runner (order / stop / undo / toasts), and
   the board interactions.
