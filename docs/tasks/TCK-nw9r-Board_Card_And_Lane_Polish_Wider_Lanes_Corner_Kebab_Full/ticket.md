---
id: TCK-nw9r
was: TCK-0109

title: 'Board card and lane polish — wider lanes, corner kebab, full titles'

status: done
closed: 2026-10-29T22:16:31Z
status_changed: 2026-10-29T22:16:31Z

theme: web-ui

release:

created: 2026-10-29T21:57:33Z

blocks: []

related: [TCK-8et9]

parent:

rank:
---

# Description

Follow-up to TCK-8et9, from a 2026-10-29 review of the board on a wide screen.

## Lanes don't fill the screen
- `.column { max-width: 320px }` (Board.svelte) leaves an empty band to the right when Closed is collapsed. Raise the cap to ~420px. Don't go fully fluid: very wide cards read worse.

## Kebab takes a whole column of width
- `.card` is a flex row: the `.open` link, then CardMenu as a full-height sibling column, so the title AND the footer lose width on every row.
- Position the kebab absolutely in the top-right corner, on the id row. Reveal it on hover/focus-within; keep it always visible on touch (it's the touch move path, TCK-649q).

## Long titles get cut off with no ellipsis
- An unbroken token (e.g. `api_theme_and_link_writes_stay_single_…`) overflows the line, so the 2-line clamp never shows "…". Add `overflow-wrap: anywhere` to `.title`.
- Give the card a native `title=` tooltip with the full title.

## Done when
- At 1440px+ with Closed collapsed, the lanes use the width.
- Title and footer run to the card's right padding.
- Long single-token titles wrap and clamp with an ellipsis.
- Playwright board specs and baselines updated.
