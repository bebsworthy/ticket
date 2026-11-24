# Plan filters and peek

## Server

`PlanTicket` and `unplanned` (`crates/ticket/src/plan.rs:220`, `:344`, built around `:501`) gain `theme`, `release`, `parent` and `was` (nullable), read in the same queries: no query per ticket. Additive JSON on `GET /api/projects/{CODE}/plan` and `ticket plan --json`; the markdown and `MD_FMT_VERSION` do not move. Tests: `tests/cli/plan.rs` and the plan API parity test.

## Filtering (`lib/plan.ts`, pure)

- Lay out the **whole** plan first (`planLayout`, `planOrder`), then filter. Predicate: the shared one, `matchesFilters` (text through `textMatches`, so ids and `was` match at any length). Deleted tickets match like others.
- A stream with no match is dropped, then a step with no stream. **Today `index === 0` is titled "Ready now"** (`Plan.svelte`): keep the real step index, so a "Then" step never becomes "Ready now".
- Computed from the full plan, never from what is shown: chips, state, progress bar and `done/total`, `after`, `unblocks`, blockers, current ticket.
- A stream with hidden tickets ends with a muted line: `3 hidden by filters`, or `3 hidden by filters, including Next` when its current ticket is one of them.
- Done block: shown streams and shown tickets in its counts. Unplanned: filtered; when all are hidden it says so instead of "Every todo ticket is in a stream".
- Nothing left anywhere: "Nothing matches these filters" with Clear. The no-plan empty state wins over it.
- The filter bar shows on Plan with no options on the right. Release options come from the full plan plus the active value.

## Peek

`createPeek` + `PeekDrawer`, as in `History.svelte` (`?peek=`, popstate, Esc, plain clicks only). Plan gets `feed` as a prop (the drawer needs it). Rows keep their `href`.

## Tests and done when

- Unit: the filter (dropped stream, dropped first step keeps "Then", hidden Next, unplanned, all hidden), `was` and id text.
- Playwright: filter carried from Board; hide and clear; peek open, swap, Esc, Back, ⌘-click.
- `just check`, `just e2e` green. SPEC §7 "Plan view and API" and §4.7/§6 where the JSON is described, version bump, CHANGELOG.
