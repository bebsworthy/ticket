---
id: TCK-8et9
was: TCK-0098

title: 'Board UX pass — column layout, card anatomy, grouping, filter bar, keyboard'

status: done
closed: 2026-10-22T21:37:27Z
status_changed: 2026-10-22T21:37:27Z

theme: web-ui

release:

created: 2026-10-22T19:21:58Z

blocks: []

related: [TCK-70dh, TCK-ntvm, TCK-nw9r, TCK-q1fd, TCK-xqqq]

parent:

rank:
---

# Description

UX/UI review findings for the kanban board (2026-10-22 review). Grouped here; split into child tickets as they're picked up.

## Layout
- Columns are equal-width at every viewport: at 1440px an empty `doing 0` column takes as much room as a full one. Cap column width (~320px) and let empty columns shrink.
- The closed section sits below the fold as one very long `done` column. Consider done/canceled as narrow, expandable columns on the right instead of a separate section.
- Empty columns: show a drop hint rather than a tall blank panel.

## Cards
- The id wraps (`TCK-` / `0067`) when the theme chip is long. Keep the id on one line (`white-space: nowrap`), move the theme chip to the footer row.
- The footer date has no label (it's the creation date). Show a relative age ("3w") or last-updated, with the absolute value in the tooltip.
- Cards are `<button>`s driving `router.go` — no ⌘/middle-click to open in a new tab, no URL on hover. Make them `<a href>` with router interception.
- Card menu only has Move to / Open / Copy ID. Add move to top/bottom, set theme, copy brief, delete.

## Grouping
- "by theme" nests groups inside each column and each card still shows the chip of its own group. Hide the chip when grouped; consider true swimlanes (one row per theme across all columns).

## Filter bar
- Labels above each control push the bar onto two rows. One toolbar row: search · theme · release · group · active-filter count · clear.

## Creating tickets
- The `+ New` composer pushes the whole board down (layout shift). Add a per-column `+` that presets status; the composer should inherit the active theme filter.

## Keyboard
- Add h/l to move the cursor between columns, and a real key for new ticket (the help sheet lists `+ New` as if it were a key).
