---
id: TCK-hr1p

title: 'A chip on a ticket page opens nothing: the origin in history is a Svelte proxy'

status: done
closed: 2026-11-24T21:14:19Z
status_changed: 2026-11-24T21:14:19Z

theme: web-ui

release:

created: 2026-11-24T20:51:54Z

blocks: []

related: []

parent:

rank:
---

# Description

## From the user (2026-11-24)

> bug: the list of linked ticket doesn't allow opening a ticket when clicking in the list

Seen on TCK-1re7's page (Links: 4 children, 6 related). The console:

> DataCloneError: Failed to execute 'pushState' on 'History': #<Object> could not be cloned (Router.push, Router.go)

## Cause

A ticket page carries its origin (where it was opened from) in its history entry. The router kept it in `$state`, a deep Svelte proxy, and gave that proxy to `history.pushState` for the next ticket. A browser cannot clone a proxy, so `pushState` threw and nothing happened.

- Affected: every in-app move from a ticket page with an origin to another ticket: link chips, references in a text, the palette, similar rows, the toast's "Open blocker". After a reload too (`history.state` survives it).
- Not affected: a ticket page without an origin (opened by its URL), Esc, the breadcrumb, the sidebar, the drawer.
- Since TCK-jg75 (858d61a). jsdom does not clone the state, and no e2e test went from a ticket with an origin to another, so no test saw it.
- Fix: `$state.raw`; the origin is never changed in place.

## A second, separate finding: the leave prompt

Found while looking for the cause above; not what the user saw.

| Case | Result |
| --- | --- |
| Ticket has unsaved edits, the native `confirm` is dismissed | stays, as designed |
| Same, the browser answers `confirm` itself with no (further dialogs blocked, some embedded browsers) | nothing happens, no message |
| Draft restored after a reload, then any in-app link | same: the page cannot be left |

And Cmd/Ctrl+click, middle click and "Open in new tab" were not possible on a chip: it was a `<button>`, not a link.

## Proposal

1. **The origin is raw state**, as above.
2. **Chips are links.** Parent, child, related, blocks, blocked-by chips and the readiness strip's blockers become `<a href="/CODE/t/ID">` with the router's `isPlainClick` rule, as board cards do.
3. **The leave prompt is in the app.** `router`'s leave guard and the detail's pane-switch prompt stop using `window.confirm` and use a dialog of the app. Same words and choices. Esc or Stay keeps the page; Leave runs the navigation that was asked for. `beforeunload` stays native.

## Done when

- From a ticket page opened from the board, and after a reload, each kind of chip opens its ticket, as do references, the palette, similar rows and the toast; Esc and the breadcrumb still go back to the board; no error on the page.
- Plain click opens; Cmd/Ctrl/middle click opens a new tab.
- With unsaved edits and `window.confirm` stubbed to return false, clicking a chip shows the dialog, and Leave opens the ticket with the draft kept.
- The drawer's swap and close, the palette, the sidebar and Esc go through the same dialog.
