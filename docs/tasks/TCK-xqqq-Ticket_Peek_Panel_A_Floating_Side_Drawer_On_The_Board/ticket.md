---
id: TCK-xqqq
was: TCK-0111

title: 'Ticket peek panel — a floating side drawer on the board'

status: done
closed: 2026-10-29T22:16:31Z
status_changed: 2026-10-29T22:16:31Z

theme: web-ui

release:

created: 2026-10-29T21:57:33Z

blocks: [TCK-q1fd]

related: [TCK-8et9]

parent:

rank:
---

# Description

Read a ticket without leaving the board: a floating right-hand drawer.

- Space (or clicking a card) on the selected card opens the peek. Esc closes it. j/k/h/l keep moving the board selection, and the peek follows it.
- Reuse the Detail.svelte content: description, links, questions, comments. Don't fork it.
- Linkable through a URL parameter (`?peek=TCK-NNNN`), not a new route. Browser back closes it.
- ⌘/middle-click on a card still opens the full detail page (the TCK-8et9 `<a href>` behaviour).
- Narrow viewports: the peek goes full screen.

## Done when
- The peek opens and closes and follows the selection.
- The URL round-trips.
- No regression in card DnD or the card menu.
- Playwright covered.
