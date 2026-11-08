---
id: TCK-0109
title: 'Board card and lane polish — wider lanes, corner kebab, full titles'
status: done
theme: web-ui
release:
created: 2026-10-29T21:57:33Z
modified: 2026-10-29T22:16:31Z
closed: 2026-10-29T22:16:31Z
status_changed: 2026-10-29T22:16:31Z
history:
- backlog@2026-10-29T21:57:33Z
- done@2026-10-29T22:16:31Z
revision: d08ba883adc1b857
blocks: []
related: [TCK-0098]
parent:
---

# Description

Follow-up to TCK-0098, from a 2026-10-29 review of the board on a wide screen.

## Lanes don't fill the screen
- `.column { max-width: 320px }` (Board.svelte) leaves an empty band to the right when Closed is collapsed. Raise the cap to ~420px. Don't go fully fluid: very wide cards read worse.

## Kebab takes a whole column of width
- `.card` is a flex row: the `.open` link, then CardMenu as a full-height sibling column, so the title AND the footer lose width on every row.
- Position the kebab absolutely in the top-right corner, on the id row. Reveal it on hover/focus-within; keep it always visible on touch (it's the touch move path, TCK-0078).

## Long titles get cut off with no ellipsis
- An unbroken token (e.g. `api_theme_and_link_writes_stay_single_…`) overflows the line, so the 2-line clamp never shows "…". Add `overflow-wrap: anywhere` to `.title`.
- Give the card a native `title=` tooltip with the full title.

## Done when
- At 1440px+ with Closed collapsed, the lanes use the width.
- Title and footer run to the card's right padding.
- Long single-token titles wrap and clamp with an ellipsis.
- Playwright board specs and baselines updated.
