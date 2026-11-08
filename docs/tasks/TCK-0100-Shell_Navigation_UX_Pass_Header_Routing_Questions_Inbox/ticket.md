---
id: TCK-0100
title: 'Shell & navigation UX pass — header, routing, questions inbox, themes page'
status: done
theme: web-ui
release:
created: 2026-10-22T19:21:58Z
modified: 2026-10-22T22:36:19Z
closed: 2026-10-22T22:36:19Z
status_changed: 2026-10-22T22:36:19Z
history:
- backlog@2026-10-22T19:21:58Z
- done@2026-10-22T22:36:19Z
revision: 716ee3fb59261f68
blocks: []
related: [TCK-0101]
parent:
---

# Description

UX/UI review findings for the app shell, navigation, the questions inbox and the themes page (2026-10-22 review). Grouped here; split into child tickets as they're picked up.

## Header / nav
- The nav mixes pill buttons (`+ New`, active `board`) with plain text links. Use one tab style with a clear active state.
- `questions Q 2` repeats itself — the badge only needs the number.
- No visible search entry on desktop; add a "Search ⌘K" field/button (the `jump` and `?` buttons only appear at narrow widths).
- On a phone the header wraps to three rows (~145px of chrome). Collapse into a menu; drop the `project` label.
- The theme toggle shows the current mode, not what a click does. Consider a system / light / dark choice.
- The project switcher renders blank when the served project isn't in the registry — show the served project anyway.

## Routing
- The 404 page has no nav and no way back. Render it inside the shell with a link to the board.
- `/TCK/TCK-0091` is the natural URL guess and 404s. Accept `/:code/:id` as an alias of `/:code/t/:id` (ids are unambiguous).

## Questions inbox
- Every question starts collapsed, but the page exists to answer them. Expand the first one, show suggestions inline.
- Keyboard flow: j/k to move, 1–9 to pick a suggestion, Enter to approve.
- Show the ticket's status/theme on each row; consider grouping by ticket.

## Themes page
- Three color inputs (native picker, hex field, swatches) — keep swatches + a "custom" option.
- Themes without a color show an empty swatch and a gray chip on cards. Auto-assign a palette color on create.
- "in use" counts should link to the board filtered by that theme.
- `delete` isn't styled as dangerous, `create` isn't primary; the actions column draws double borders.
- The page uses ~40% of the width; put the create form beside the table or as a "+ New theme" row.
