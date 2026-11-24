---
id: TCK-hr1p

title: 'Link chips do nothing when the leave prompt is blocked, and cannot open in a new tab'

status: todo
closed:
status_changed: 2026-11-24T20:52:11Z

theme: web-ui

release:

created: 2026-11-24T20:51:54Z

blocks: []

related: []

parent:

rank: 65536
---

# Description

## From the user (2026-11-24)

> bug: the list of linked ticket doesn't allow opening a ticket when clicking in the list

Seen on TCK-1re7's page (Links: 4 children, 6 related).

## What was found (2026-11-24)

| Case | Result |
| --- | --- |
| Chip clicked on the page, in the board drawer, after live updates (Chromium, WebKit) | opens |
| Same, ticket has unsaved edits, browser shows the native `confirm` and it is dismissed | stays, as designed |
| Same, the browser answers `confirm` itself with no (further dialogs blocked, some embedded browsers) | **nothing happens, no message** |
| Draft restored after a reload, then any in-app link | same: the page cannot be left |
| Cmd/Ctrl+click, middle click, "Open in new tab" on a chip | not possible: a chip is a `<button>`, not a link |

The blocked `confirm` is the only case found where a click does nothing. Not confirmed as the user's case.

## Proposal

1. **Chips are links.** Parent, child, related, blocks, blocked-by chips and the readiness strip's blockers become `<a href="/CODE/t/ID">` with the router's `isPlainClick` rule, as board cards do.
2. **The leave prompt is in the app.** `router`'s leave guard and the detail's pane-switch prompt stop using `window.confirm` and use a dialog of the app. Same words and choices. Esc or Stay keeps the page; Leave runs the navigation that was asked for. `beforeunload` stays native.

## Done when

- Plain click opens; Cmd/Ctrl/middle click opens a new tab.
- With unsaved edits and `window.confirm` stubbed to return false, clicking a chip shows the dialog, and Leave opens the ticket with the draft kept.
- The drawer's swap and close, the palette, the sidebar and Esc go through the same dialog.
