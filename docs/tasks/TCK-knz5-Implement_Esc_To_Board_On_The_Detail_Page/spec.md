# TCK-knz5 — implement esc-to-board on the detail page

## Goal

The `?` shortcut sheet advertises "esc (detail) — back to the board", but
Detail.svelte's only window-level handler was cmd+S; Escape merely blurred
the editor textarea via a per-element handler. Keyboard users had to reach
for the pointer or the browser back button (audit CURRENT-UI-AUDIT F1).
Escape on detail must route back to the board.

## Fix

Extend `onWindowKeydown` in `spa/src/routes/Detail.svelte` (the cmd+S
handler; no new module, state, or template) with an Escape leg calling
`router.go("/<code>")` — the same programmatic path the nav buttons use,
so the dirty leave guard ("unsaved edits — leave?") applies unchanged.
Deferrals, in order: an event already consumed by a focused surface
(`defaultPrevented`), typing targets (`input, textarea, select,
[contenteditable]` — the house rule Board.svelte's `typingInto` carries),
the global overlays (`palette`/`help` close themselves on their own Esc),
an in-flight save, and the detail-local floating surfaces (relations
picker, comment thread, comment composer — v1 keeps their Esc ownership).
The whole feature lives inside the one function plus a 3-line helper so
TCK-3fbb (Bits UI) can rewrap it wholesale.

## Acceptance criteria

- Clean Esc on detail navigates to the board; no confirm.
- Dirty Esc confirms natively: dismiss stays on the detail, accept
  navigates with the draft kept in localStorage.
- Esc with the palette or help sheet open never navigates.
- Esc with the relations picker, comment thread, or comment composer open
  never navigates.
- Esc in the source textarea blurs first; the second Esc navigates.
- Esc while a save is in flight never navigates.
- vitest (`spa/tests/detail.test.ts`) and editor e2e
  (`spa/e2e/editor.spec.ts`) cover the matrix; `just check` and Playwright
  green.
