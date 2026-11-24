# Sidebar navigation

Agreed mockup: [sidebar-navigation.html](assets/sidebar-navigation.html) (sample data; it does not draw List, Plan, the Display menu, the phone panel or a ticket page). Checked against the code 2026-11-24.

Built in three parts, one commit each. Details and "done when" are in each part's spec:

1. **TCK-jg75** — view URLs, shared filter row, where a ticket page goes back to. Ships under today's top bar.
2. **TCK-rxzg** — Plan filters (hide) and peek. Needs part 1.
3. **TCK-f5at** — the sidebar shell. Needs part 1.

Parts 2 and 3 can run in parallel; both touch `Plan.svelte` (2: script and markup, 3: the media query and title row).

## Decisions

- **q-5p331y0:** Timeline keeps status, range and zoom in the row. Active/closed, sort, grouping, forecast and the legend go in a Display menu; the summary stays above the chart.
- **q-4hf271d:** Plan hides tickets that don't match (not the recommended dim).
- **The URL you land on wins.** Filters live in one per-project state; every in-app link to a view is built from it. A typed, linked or Back URL replaces it.
- **A view's own options survive a switch** within the session (Timeline's range and zoom are still there when you come back), as part of that state.
- **Where a ticket goes back to:** the sidebar destination it was opened from (Questions and Themes included), else the last view used. The bare `/:code` uses the same last view.
- **New ticket** outside Board and List goes to whichever of the two was used last, as today it goes to the board. Timeline and Plan do not host the composer.
- **Plan needs a small server change:** its tickets carry no theme, release or parent. The sidebar itself needs none.
- `goToPicker` and the picker stay for a server with no project, a failed health check and the 404.

## Done when

The three parts are done and the description holds end to end in a browser, light and dark, at desktop, ~1100 px and phone width.
