# Analysis (live repro + code)

**Root cause — the menu is clipped by two scroll containers, not by the card.**
`CardMenu`'s `.menu` is `position: absolute` anchored to the kebab's `.wrap`.
As a flex child of `.card` the wrap stretches to the card's full height, so the
menu actually drops just below the card's bottom edge — into ancestors that
clip:

1. `.open-grid .body { overflow-y: auto; max-height: 100% }` — the column body
   scroller (Board.svelte:770-775)
2. `.columns { overflow-x: auto }` — the horizontal lane scroller (Board.svelte:761);
   `overflow-x` forces `overflow-y` to compute to `auto`, so it clips vertically too

Live repro (KITE board, 1280x720, kebab on KITE-0009 — last card in *doing*):

- "Move to…" page is 164px tall; **only 76px visible (46%)** — back/idea/backlog
  visible, todo/doing/done/canceled clipped flush at the body scroller's edge
  (menu spans y 288.5-452.5, body bottom 364.5, columns bottom 405.5).
- Bonus defect: opening the menu focuses its first item and the browser
  **auto-scrolls the column body (scrollTop 0 -> 79)** — the whole column's
  cards jump up when a menu opens near the bottom.
- The clipped remainder is technically reachable by scrolling the column
  (scrollHeight grew 370 -> 537: the abspos menu contributes to the scroller's
  overflow), which is why it reads as "renders inside the card / unusable"
  rather than "missing". The root page (3 items) clips the same way on a short
  viewport / short column.

## Fix options

Svelte has no built-in portal (unlike React's `createPortal`); three shapes:

- **a) Inline `position: fixed` anchored from the kebab rect** — the TCK-0039
  drag-ghost precedent (TicketCard.svelte's comment documents the exact trap:
  scoped `.card` CSS out-specifies class rules, so positioning must go INLINE).
  Fixed escapes every scroll-container clip; verified live: **no ancestor has
  transform/filter/perspective/will-change/contain** up to `<html>`, so the
  containing block is the viewport. Needs close-on-scroll. Zero dependencies.
- **b) Portal action to `document.body` + fixed positioning** — Svelte's idiom
  is a ~6-line `use:portal` action that re-parents the node at mount. Fixes
  clipping AND stacking by construction, but still needs the same rect math to
  anchor to the kebab, and the outside-press check
  (`closest("[data-menu-root]")`) must grow to include the portaled surface,
  since the menu no longer lives in the menu-root subtree.
- **c) HTML `popover` attribute** — the platform's portal-equivalent for menus:
  top layer (above everything, unclipped by construction), free light-dismiss +
  Escape. Positioning is still ours (CSS anchor positioning is Chromium-only).
  Would delete the outside-press handler and the z-index.

**Recommendation: (a)** — smallest diff, matches house style (CSS-first, zero
runtime deps, TCK-0039 precedent inline-fixed). Keep the focus/keyboard/
outside-press logic; add close-on-scroll for the column scrollers.

## Test impact

`spa/tests/board.test.ts` and `spa/e2e/board.spec.ts` drive the card-menu flows
(move/copy); the fix must keep those selectors stable.


# What shipped (2026-08-28)

Option (a) as recommended: `CardMenu` anchors its `.menu` INLINE-fixed from
the kebab's viewport rect (TCK-0039 precedent), flips above when below would
overflow the viewport, focuses the first item with `preventScroll` (kills the
column auto-scroll jump), and closes on any scroll via a window-capture
listener. No portal, no new dependency; verified live that no ancestor has
transform/filter/perspective/will-change/contain, so fixed resolves against
the viewport.

- `spa/src/components/CardMenu.svelte` — anchor effect + scroll-close +
  preventScroll; `.menu { position: fixed }` (left/top inline).
- `spa/e2e/board.spec.ts` — regression test, both legs: 1280x720
  (fixed + all 7 rows hit-testable + column scrollTop stays 0 + closes on
  scroll) and 1280x400 (flips above, fully inside the viewport).
- Gates: vitest 211, playwright 46/46, `just check` green, bundle 87.3 KB
  gzip. Live-verified on KITE (KITE-0009 kebab, last card in doing): all
  items reachable, no column jump.
