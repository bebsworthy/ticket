# Flaky board e2e: keyboard menu move (Enter falls through)

## Problem

`spa/e2e/board.spec.ts:317` ("keyboard menu move (no pointer)") failed
intermittently under load in late August, in 3 of 6 and 2 of 10 runs. It
failed in two ways: `card-menu-back` never got focus, or an Enter routed to
the detail page `/BRD/t/BRD-0001`.

## Reproduction status: not reproduced on today's tree (reasoned)

Run on 2026-11-14 against the committed dist, with 14 busy-loop processes
on a 12-core machine:

- this test alone, `--repeat-each 20 --workers 1`: **20/20 pass**
- the whole `board.spec.ts`, `--repeat-each 6 --workers 1`: **168/168 pass**

The code around the test has changed since the ticket was filed (85c8db3 is
the August tree):

- TCK-0098 made the card's open control a link (`TicketCard.svelte:307`).
  A plain click now opens the **peek** (`TicketCard.svelte:278-281` →
  `Board.svelte:809-813`, URL `/BRD?peek=…`), not the detail route. In the
  August tree, any plain click or Enter on the card's `<button class="open">`
  called `open()`, which goes to `/BRD/t/…` (85c8db3
  `TicketCard.svelte:157-172`).
- TCK-0098 also gave the board's global Enter a target guard
  (`Board.svelte:1284-1293`). In the August tree it was unconditional
  whenever a cursor was set (85c8db3 `Board.svelte:764`).

So signature 2, as observed, is now only reachable through the menu's
"Open" item, or the board Enter handler when a cursor is set. Neither
happens in this test, because `selectedId` is null on a fresh `goto`.

## Root cause (reasoned from the code)

**1. The test sends keystrokes before the menu has finished moving focus.**
Opening the menu and flipping its page start up to three focus movers. Each
runs at a microtask or a tick after the state change:

- CardMenu's own `focusFirstItem`, a `queueMicrotask` run from an effect on
  `open`/`menuEl`/`page` (`spa/src/components/CardMenu.svelte:99-112`).
- bits' `MenuOpenEvent` handler and the content's `onfocus` handler. Both
  call `afterTick(() => rovingFocusGroup.focusFirstCandidate())`
  (`node_modules/bits-ui/dist/bits/menu/menu.svelte.js:751-758`, `:897-901`).
- bits' FocusScope `MutationObserver`. When the focused item is removed by
  the page flip, it refocuses the first tabbable element or the container
  (`node_modules/bits-ui/dist/bits/utilities/focus-scope/focus-scope.svelte.js:144-160`).

The test's gates don't wait for focus to settle:

- `await expect(move).toBeVisible()` passes as soon as the item has a box.
  That includes the frames where bits' floating wrapper is still parked
  off-screen at `translate(0, -200%)` waiting for floating-ui
  (`.../floating-layer/use-floating-layer.svelte.js:133-135`).
- `move.press("Enter")` **re-focuses the item itself**: Playwright calls
  `element.focus()` and then sends the CDP key events. That races the focus
  movers above. If one of them, or a late floating-ui update, runs between
  Playwright's focus and its keyDown, the Enter lands on another element.
- The final `ArrowDown ×2, Enter` assumes focus is on `back`, then `idea`,
  then `backlog`, but only the first of those is asserted.

Under load the gaps between these steps grow, which is why the test only
failed on a busy machine.

**2. Contributing product weakness.** `onBoardKeydown`
(`spa/src/routes/Board.svelte:1235-1293`) is a `<svelte:window>` listener.
Its Enter branch routes to `/t/<selectedId>` unless the target is inside
`a, button`. bits menu items are `div[role=menuitem]`. The handler doesn't
check `event.defaultPrevented`, even though bits' item `onkeydown` already
consumed the key (`menu.svelte.js:1067-1082`). So with a board cursor set,
Enter on any card-menu item does the menu action **and** opens the cursor
card's detail page. This test doesn't set a cursor, so it is latent here.
In the August tree the branch had no target check at all, which is one way
a stray Enter could reach detail.

**3. Possible contributor to signature 1.** CardMenu closes the menu on any
capture-phase scroll outside it (`CardMenu.svelte:115-126`). If a late
layout scroll or a scroll caused by focus lands between the open and the
flip, the menu closes, focus goes back to the kebab, and the next Enter
re-opens it on the root page. `back` is then never focused. Not proven.

## Proposed change

**Test (primary): gate every keystroke on observed focus, and never
re-focus.**

```ts
await menu.focus();
await expect(menu).toBeFocused();
await page.keyboard.press("Enter");                 // open
const move = page.getByTestId("card-menu-move");
await expect(move).toBeFocused();                   // menu mounted, focus settled
await page.keyboard.press("Enter");                 // flip (no locator.press re-focus)
await expect(page.getByTestId("card-menu-back")).toBeFocused();
await page.keyboard.press("ArrowDown");
await expect(page.locator('[data-testid="card-menu-status"][data-status="idea"]')).toBeFocused();
await page.keyboard.press("ArrowDown");
const backlog = page.locator('[data-testid="card-menu-status"][data-status="backlog"]');
await expect(backlog).toBeFocused();
await page.keyboard.press("Enter");
await expect(page).toHaveURL(/\/BRD(\?|$)/);        // never routed
```

A failure then names the step that lost focus instead of timing out later
on a board locator. Apply the same pattern to the other keyboard menu
tests in the file (menu top/bottom, theme page, delete) wherever they use
`locator.press` on menu items.

**Product (small, defensive).** In `onBoardKeydown`, return early when
`event.defaultPrevented`, or when the target is inside `[role="menu"]` or
`[data-menu-root]`. A primitive that consumed a key then owns it, and Enter
in the card menu never opens the cursor card as well. Leave the
scroll-close in place: it is the intended TCK-0045 behaviour.

## Contract impact

- No Rust, CLI, golden, `MD_FMT_VERSION`, schema or SPEC change.
- The product guard edits SPA source, so rebuild the committed
  `crates/ticket/spa/dist/` with `just spa` (byte-deterministic, never
  hand-edited). Initial-JS budget unaffected.
- Add a CHANGELOG line: "Enter inside a card menu no longer also opens the
  board cursor's ticket".

## Test plan

1. Update the test as above.
2. New regression test "Enter inside the card menu never routes the cursor
   card": `goto /BRD`, press `j` to set a cursor, open BRD-0001's kebab
   from the keyboard, Enter on "Move to…". Assert the URL is still `/BRD`
   and `card-menu-back` is focused. It must fail without the Board guard
   and pass with it.
3. Run the stress loops under load (14 busy loops, as in the reproduction
   above):
   - `npx playwright test e2e/board.spec.ts -g "keyboard menu" --repeat-each 30 --workers 1`
   - `npx playwright test e2e/board.spec.ts --repeat-each 6 --workers 1`
   Use fixture and server ports away from 7887/7879 if `just dev` is
   running.
4. `just check` (SPA gates) and `just e2e` green.

## Done criteria

- The keyboard menu tests assert focus at every step and use no
  `locator.press` on menu items.
- The Board Enter guard has landed with its regression test, and dist is
  rebuilt.
- Both stress loops pass with 0 failures under load.
- `just check` and `just e2e` are green.
