## Goal

Make the web SPA usable on phones (and pleasant on tablets) without
regressing the desktop experience: every surface reachable by touch,
no gesture dead zones, layouts that fit 360–430 px viewports.
Verification surface is desktop-browser mobile emulation (Playwright
iPhone-class project); real-device access and on-device verification
are TCK-vrm8's scope (ruling q-000013). This spec is the analysis of
record; implementation may split into per-area tickets.

## Method (evidence, not vibes)

Two passes, 2026-08-29:

1. **Static audit** — every route and component read end to end
   (`App`, `Root`, `Board`, `Detail`, `Themes`, `Questions`, and all
   16 components under `spa/src/components/`), plus `tokens.css`,
   `index.html`, `playwright.config.ts`, `scripts/shot.mjs`.
2. **Live probe** — hermetic KITE world (7 seeded tickets, theme,
   question, description), `ticket serve` on :7893, Playwright
   chromium with the iPhone 13 device descriptor (390×844, DPR 3,
   touch, mobile UA). Screenshots of board / grouped board / detail /
   detail-edit / questions / themes / palette / card menu; computed
   style + overflow probes. Card menu verified to open on tap.

## Ground truth (what the code says today)

- The ONLY responsive rules in the app are three media queries in
  `Detail.svelte` (60rem sidebar stack, 45rem editor split) and the
  global `prefers-reduced-motion` block (`tokens.css:105`). The
  viewport meta is correct (`index.html:5`).
- Board cards carry `touch-action: none` (`TicketCard.svelte:257`)
  because "pointer DnD owns touch gestures on cards"; DnD arms window
  pointer listeners on `pointerdown` with a 5 px threshold
  (`TicketCard.svelte:94,106-133`).
- The shell header is a non-wrapping flex row: project switcher +
  "+ New" + board/themes/questions nav + ThemeToggle
  (`App.svelte:69-127`).
- The palette opens ONLY via the ⌘K/ctrl-K window keydown
  (`App.svelte:53-58`); the `?` shortcut sheet likewise has no
  pointer entry point anywhere.
- `ticket serve` binds loopback only; there is no `--host` flag
  (`serve --help`, SPEC §7).
- e2e runs one desktop viewport (`playwright.config.ts`);
  `scripts/shot.mjs` has a single 1440×900 entry in `sizes`.

## Rulings (questions answered 2026-08-29)

- q-000013 **serve access: defer.** This ticket is SPA-only and is
  verified through desktop-browser mobile emulation. Real-device
  access (opt-in `--host` or tunnel recipe) and the on-device matrix
  live in TCK-vrm8 (blocked-by this one).
- q-000014 **board layout: keep the lanes.** The horizontal lane grid
  stays on phones; the fix is touch scrolling + a scroll affordance
  (edge fade / snap). No stacked/accordion restructure.
- q-000015 **touch move path: kebab-only for v1.** The card kebab
  menu's Move-to… (verified working on tap) is the sanctioned touch
  path. Touch drag-and-drop stays out of scope; mouse DnD is
  unchanged.
- q-000016 **palette/help entry: coarse pointers only.** Header
  buttons appear only on coarse-pointer/no-hover devices; desktop
  stays keyboard-first and visually unchanged.

## Findings

Ordered by severity; file refs are the fix sites.

- **F1 (critical) — touch scrolling is dead on the board.**
  `touch-action: none` on `.card` means a touch gesture starting on a
  card never scrolls — not the column body, not the lane grid, not the
  page. Cards tile essentially the whole board surface, so phones
  cannot scroll the board at all except from the thin gutters. Live
  probe: computed `touch-action: none`; lane grid `scrollWidth` 968 px
  inside a 358 px client. `Board.svelte`'s height-capped workspace
  (`.board { height: calc(100vh - 7rem) }`) makes internal scrolling
  load-bearing, which makes this fatal rather than annoying.
- **F2 (high) — shell header overflows 390 px.** The nav row does not
  wrap; on iPhone width the `questions` nav item is clipped and the
  ThemeToggle is fully off-screen. Dark mode's only other entry is the
  palette (⌘K — see F3), so theme switching is unreachable on touch.
- **F3 (high) — command palette + help sheet are keyboard-only.**
  ⌘K and `?` are the only openers (`App.svelte:53-64`); no button
  anywhere renders them. On touch both features are absent. Verified
  in the live probe (palette only via synthetic keydown).
- **F4 (high) — DnD is mouse-tuned and coupled to F1.** 5 px drag
  threshold, no long-press requirement, ghost follows raw pointer
  moves; a finger scroll attempt arms a ghost drag. With q-000015 the
  fix is one-sided: qualify drag start to `pointerType === "mouse"`
  and release `touch-action` on cards, so touch never enters the DnD
  path at all.
- **F5 (high) — lane grid has no mobile affordance.** On 390 px
  ~1.4 of six lanes are visible (968 px content in 358 px), with no
  edge fade, scroll hint, or snap. Keep per q-000014; add the
  affordance.
- **F6 (medium) — viewport-height math is unstable.** `100vh` in
  `.board` height, palette list `max-height: 46vh`, composer panels'
  `calc(100vh - 16px)`: iOS/Android dynamic toolbars make vh lie;
  `dvh`/`svh` (with a fallback) is the fix. The `.board` 7rem chrome
  assumption is also desktop-shaped — the wrapping filter block alone
  is ~330 px tall on phones.
- **F7 (medium) — tap targets are below guidance.** Nav links,
  kebab, theme toggle, "+ add", relations remove `×`, bulk-bar
  controls: ~18–24 px effective height (2px/6px paddings at 12 px
  font). WCAG 2.5.8 floor is 24 px; iOS HIG is 44 pt. Comment markers
  already grow a ~24 px hit area via `::after` (`CommentableDoc`) —
  that's the in-house pattern to generalize.
- **F8 (medium) — detail page on mobile buries its actions.** The
  60rem stack works, but metadata/links/similar/sync render below the
  ENTIRE document; in edit mode the Save bar sits below a
  `min-height: 26rem` source textarea. On a phone, status is the only
  meta field reachable without a long scroll; Save requires scrolling.
- **F9 (medium) — bulk selection has no touch path.** Membership is
  shift/ctrl/⌘-click only (`Board.svelte:608-618`); the whole bulk bar
  is dead code on phones. Out of scope for v1 (see Non-goals) — with
  q-000015's minimalism, a touch multi-select rides a future ticket
  alongside touch DnD if wanted.
- **F10 (low) — questions inbox row is cramped** at 390 px: nowrap
  title elides to ~1 word (`Questions.svelte` `.line`); content
  survives but the title is lost. Wrap the header to two rows under a
  breakpoint.
- **F11 (low) — themes table has no overflow guard.** Four narrow
  columns fit today; long slugs/names will blow it out. Wrap in a
  horizontal-scroll container or restructure under a breakpoint.
- **F12 (low) — anchored comments need device verification.**
  Selection → floating 💬 button rides `selectionchange` + fixed
  positioning; on touch, long-press selection works but the OS
  selection callout can occlude the button, and the composer/thread
  panels (`max-width: 22rem`, `clampX` reserving 360 px) are
  near-full-width on phones. Serviceable in emulation; the panel
  clamp is in scope here, the on-device confirmation is TCK-vrm8's.
- **F13 (low) — no safe-area handling.** Fixed surfaces (bulkbar,
  toasts, palette overlay) use 16 px insets; notched phones'
  home indicator overlaps. `viewport-fit=cover` + `env(
  safe-area-inset-*)` padding on the fixed layers (CSS-only; verify
  on device in TCK-vrm8).
- **F14 (deferred — gate for real devices only).** `ticket serve` is
  loopback-only by design (SPEC §7, no auth). Ruled out of scope here
  (q-000013) → TCK-vrm8. No server/Rust changes in this ticket.
- **F15 (testing debt) — no mobile leg in CI.** Playwright has one
  desktop project; `shot.mjs` one size. Add an iPhone-class project
  (`hasTouch`, 390×844) with state-agnostic specs per the acceptance
  list, and a mobile size in the shot harness.
- **F16 (n/a, recorded) — viewport meta and dark-theme tokens are
  already correct**; no PWA work in scope; `confirm()`-based guards
  work on mobile as-is.

## Requirements

R1 **Release touch scrolling (F1/F4, q-000015).** Remove the blanket
  `touch-action: none` from cards so vertical scroll and lane swipe
  work from any surface; qualify DnD start to mouse pointers
  (`pointerType === "mouse"` — touch pointers never arm the drag
  listeners, so no ghost can appear during a scroll). Mouse DnD keeps
  today's behavior exactly: 5 px threshold, ghost, Escape cancels,
  scroll-closes, Undo toast. The kebab menu's Move-to… is the touch
  move path (already works; verify in the mobile e2e project).
R2 **Shell fits 360 px (F2).** The header wraps or collapses; nav,
  "+ New", project switcher, and theme toggle all reachable without
  horizontal page scroll at 360 px.
R3 **Coarse-pointer entry points (F3, q-000016).** The palette and
  help sheet gain visible header buttons rendered only on
  coarse-pointer/no-hover devices (`@media (pointer: coarse)` or the
  matchMedia equivalent); desktop renders nothing new. Both surfaces
  fully operable by tap once open.
R4 **Stable viewport units + safe areas (F6/F13).** `dvh` (vh
  fallback) for board height, palette list, and panel caps; fixed
  layers gain `env(safe-area-inset-*)` padding; re-derive the board
  chrome offset for the wrapping filter block (or collapse filters per
  F11's disclosure candidate).
R5 **Tap targets (F7).** Interactive elements reach ≥ 24 px CSS
  (44 px preferred) on coarse pointers, using the `::after` hit-area
  expansion pattern where visual size must not change.
R6 **Detail ergonomics (F8).** On stacked layouts: metadata block is
  reachable without scrolling the full document (collapsed
  `<details>` by default or reordered), and the edit-mode action bar
  is sticky within the editor so Save is always visible.
R7 **Lane affordance (F5, q-000014).** The lane grid keeps its
  horizontal scroll on phones and gains an affordance (edge fade
  and/or scroll snap) so ~1.4-visible-lanes reads as swipeable; the
  390 px board shows status/count structure with no hidden content
  and no horizontal PAGE scroll (lane scrolling is in-grid).
R8 **Comment panel clamp (F12).** Composer/thread panels clamp their
  width to the viewport (no 360 px reservation on narrow screens);
  bits' collision handling keeps them on-screen. (On-device
  confirmation rides TCK-vrm8.)
R9 **Tests (F15).** Playwright iPhone-class project green in
  `cd spa && npx playwright test`; shot harness mobile size; `just
  check-spa` stays green with the initial-JS budget ≤ 300 KB gzip (no
  new runtime deps — bits-ui already covers menu/popover/dialog).

## Non-goals

- Touch drag-and-drop and a touch multi-select/bulk path (q-000015
  minimalism; the kebab closes the move loop — revisit together in a
  future ticket if one-handed triage becomes a requirement).
- Server binding / real-device access / the on-device matrix
  (q-000013 → TCK-vrm8).
- Native apps, PWA install/offline.
- Auth or multi-user concerns.
- Tablet-specific layouts: 360–768 px is the target range; ≥ 768 px
  keeps today's desktop shape.
- Re-skinning or component-library swaps; this is layout/gesture work.
- CLI changes of any kind.

## Acceptance criteria

1. On the Playwright iPhone-class project (390×844, touch): the board
   scrolls vertically from a card, lanes swipe horizontally, and the
   card kebab completes a Move-to… status change; no ghost drag
   appears during a scroll gesture.
2. At 360 px width: no element of the shell is clipped; theme toggle
   and nav all tappable; zero horizontal page scroll on board, detail,
   questions, themes (lane-grid internal scrolling excepted).
3. Palette and help open via visible buttons on coarse pointers (and
   render no new chrome on desktop) and are fully operable by tap.
4. Detail page: status editable, theme/priority/links reachable within
   one screenful of scrolling; Save visible without scrolling in edit
   mode.
5. Playwright mobile project passes in CI; `just check` and
   `just check-spa` stay green; bundle budget holds; desktop e2e
   unchanged.
6. Scope guard: no Rust/server/SPEC changes in this ticket — anything
   requiring a server change is TCK-vrm8's.

## Test plan

- **Unit (vitest):** pointer-type qualification in the card DnD
  wiring; header-wrap behavior hooks; dvh/safe-area helpers if
  extracted.
- **Playwright (new mobile project, `hasTouch: true`, 390×844):**
  touch scroll over a card; lane swipe; kebab move; palette/help
  coarse-pointer buttons open; shell-width probe (no clipped nav at
  360/390); detail stack order + sticky Save. All state-agnostic per
  the smoke spec's header contract.
- **Desktop regression:** existing Playwright project unchanged and
  green (nothing new renders; DnD semantics byte-identical).
- **Deferred to TCK-vrm8:** the on-device matrix (iOS Safari +
  Android Chrome — anchored-comment selection flow, virtual-keyboard
  palette interaction, safe-area insets).
- `scripts/e2e-loop.sh` untouched (no server changes).

## Traceability

- Analysis + probe: 2026-08-29 session (screenshots in the session
  log; probe world `/tmp/ticket-mobile-probe`).
- Rulings: q-000013–q-000016, answered by Boyd 2026-08-29.
- Follow-up: TCK-vrm8 (serve access + on-device matrix), blocked by
  this ticket.
