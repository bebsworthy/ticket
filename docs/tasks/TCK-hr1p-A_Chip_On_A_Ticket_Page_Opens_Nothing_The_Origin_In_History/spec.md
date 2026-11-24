# The origin in history is plain data; link chips are links; the leave prompt is the app's

## 0. The origin

`Router.from` is `$state.raw`: what reaches `pushState`/`replaceState` can be cloned. Every other caller passes `history.state` back or a literal. A `run` that throws leaves no question open and its `then` not run.

- Unit: `go` and `replace` between tickets with an origin, the state put through `structuredClone`.
- E2E (`ticket-links.spec.ts`): board, full page, each kind of chip, a reference, the palette, a similar row, the toast; Esc, breadcrumb and Back; the same after a reload; any `pageerror` fails.

## 1. Chips

Parent, child, blocks, blocked-by, related chips (`RelationsPanel`) and the readiness strip's blockers are `<a href="/CODE/t/ID">`.

- A plain click (`isPlainClick`) goes through `router.go`; Cmd/Ctrl/Shift/Alt and the middle button are the browser's.
- No project `code`: no `href`, inert.
- Test ids, `data-id`, `title`, classes and look stay, the satisfied look and the touch height included. `draggable="false"`, as on a board card.

## 2. The leave prompt

- `router.setLeaveGuard(() => string | null)`: the guard gives the question to ask, or null when nothing would be lost. `null` removes it and drops what it was asking.
- `router.leave(run)`: runs at once when there is no question, else asks and runs on Leave. `go`, `goToPicker` and the peek's swap and close go through it. `router.go(path, then?)`: `then` runs once there (`newTicketIn`).
- `router.ask(question, run)`: the same dialog for the pane switch. `switchTab(next, then?)`.
- One dialog (`LeaveDialog`, in the shell): the question, Stay (focused), Leave. Esc and Stay keep the page and give the focus back. Leave runs what was asked for. No other way out; its keys stay in it.
- A second navigation while it is open replaces the first one's.
- The questions keep their words. With an unsaved asset edit and unsaved ticket edits, one dialog shows both.
- It goes away with the page that asked (Back, a drawer closed by Back).
- Unchanged: `beforeunload` stays native, Back is not guarded, and the other `confirm`s stay.

## 3. Tests

- Unit: the router (clean, Stay, Leave, replace, teardown, `then`), peek (swap, close), `newTicketIn`, chips (href, plain and modified click, inert), the dialog, the detail's Esc and tab switch.
- E2E, `window.confirm` stubbed to return false: chip, sidebar, palette, Esc, pane switch, the drawer's swap, close and Esc, a draft restored after a reload, Back. Cmd/Ctrl and middle click open a tab. Phone: the sidebar panel and the drawer.
