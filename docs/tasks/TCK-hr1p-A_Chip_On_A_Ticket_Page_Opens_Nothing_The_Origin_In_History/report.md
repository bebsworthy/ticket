## Result
A ticket page opened from a board, list, timeline or plan opens other tickets again: link chips, references, the palette, similar rows, a toast's "Open blocker". The router's origin is `$state.raw`, so `history.pushState` can clone it.

Link chips are links (`<a href>`): plain click in place, ⌘/ctrl- and middle-click a new tab. Leaving unsaved text asks in the app's own dialog (Stay / Leave) instead of `window.confirm`, for navigation, the drawer and the document tabs.

## Decisions
### A move that has to ask is a continuation
`router.leave(run)` and `router.go(path, then)` instead of a boolean, because an in-app dialog answers later. One question at a time: a later move replaces the pending one, and an unmounted page or an error in the move leaves nothing pending. Undo cost: low. Source: my call

### Stay has the focus; a press outside does not answer
Esc is Stay. The dialog keeps every other key from the page, so ⌘S and ⌘K do nothing in the app while it is open. Undo cost: low. Source: my call

### The dialog closes before the move runs
Focus goes back first, so a drawer that closes after Leave still restores its own. Undo cost: low. Source: my call

### Chips take the app's font
A `<button>` chip had the browser's button font; size, colour and height (20px, 36px on touch) are unchanged. Undo cost: low. Source: my call

## Left out
- The other confirms (delete, resolve, revert, an upload placeholder) and `beforeunload` stay the browser's; Back still does not ask.
- `setParentFor`'s pending picker request stays after Stay, as it did after Cancel.

## Checked
Both failures seen first: the unit test threw `DataCloneError`, and the e2e navigations from a board-opened ticket failed with the console's error. No other `$state` value reaches `pushState` or `replaceState`.

`just check` green (1235 SPA tests, 1672 Rust tests, 12 ignored); `just e2e` 330 passed, 4 skipped. Not covered: Safari and Firefox, a real phone, the embeddings leg and `just e2e-release` (no Rust or build change).
