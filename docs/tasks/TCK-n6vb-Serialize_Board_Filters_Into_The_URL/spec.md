# Serialize board filters into the URL (residual: sort + coverage)

## Goal

Board state (theme/release/find filters + column ordering) is shareable and
reload-safe: the URL on `/<code>` carries
`?theme=<slug>&release=<digits>&q=<text>&sort=created`, restored on mount,
`history.replaceState`d on change.

## Finding (rescoped 2026-08-28)

The original report ("filters live only in component state") was stale:
**theme/release/q URL sync already shipped with TCK-gfz4** —
`parseBoardFilters(location.search)` seeds the board on mount, `syncUrl()`
replaceStates on every change (clear included), and the
`spa/src/lib/boardFilters.ts` round-trip helpers landed with tests asserting
`location.search`. The residual scope this ticket implements:

1. `sort` was localStorage-only — never in the URL, so a re-ordered board
   could not be shared or survive a cache-less reload of a shared link;
2. deep-link/reload test coverage (unit + e2e) for the whole contract;
3. the contract itself, documented here.

## URL contract

- Canonical form: `/<code>?theme=<slug>&release=<digits>&q=<text>&sort=created`.
- **Absence means default.** `sort` serializes only when non-default
  (`sort=created`); `priority` (the default) is omitted, so a bare
  `/<code>` is the canonical default state. Release stays numeric on the
  wire (`?release=3`) — the `R` prefix is display-only (TCK-7zth). `q`
  percent-encoding rides URLSearchParams.
- **Lenient parse, no rewrite on mount.** `?sort=bogus` → priority (then
  the localStorage chain); `?release=abc` → null (all releases);
  `?theme=nonexistent` → zero rows → TCK-7t5y's filtered-empty state with
  its clear button. The URL is never "corrected" on mount.
- **Sort seed order: URL > localStorage > "priority".** Parse collapses an
  absent/bogus `sort` to the default, which re-opens the per-project
  localStorage chain — only a canonical `sort=created` short-circuits it
  (a hand-written `?sort=priority` is therefore treated as unspecified).
  Writes keep riding the select's localStorage persistence.
- **clear filters preserves sort.** The clear action strips
  theme/release/q only: sort is a view preference with its own control,
  not a filter. `?sort=created` survives a clear, and `hasActiveFilters`
  continues to exclude it (clearing still empties the filter row).
- **replaceState, no history spam, router untouched by design.** Updates
  ride Board's direct `history.replaceState` in `syncUrl()`;
  `router.replace()` is deliberately NOT used — it re-parses the route and
  App's `{#key route}` would remount the whole board (per keystroke for
  `q`). The route stays path-only; `spa/src/lib/router.svelte.ts` is
  untouched by this ticket.
- **sort never touches the fetch key.** `boardListQuery` picks its wire
  fields explicitly; sort is view-only column ordering (TCK-g11v) and
  changing it refetches nothing. Filters seed before the list queries run,
  so a deep link's FIRST fetches are already filtered (no unfiltered flash).

## Acceptance criteria

- `?theme=web-ui&release=3&q=smurf&sort=created` round-trips through
  parseBoardFilters/boardFiltersSearch; `sort=created` is omitted at the
  default; only `created|priority` parse — `?sort=bogus` is priority
  (boardFilters.test.ts).
- Deep link mounts filtered on the first fetches: the unit test asserts the
  recorded `/api/tasks` calls carry theme/release/q from call one.
- Sort select ↔ URL: created → `?sort=created`, priority → no sort param;
  localStorage still written; no list refetch.
- Clear strips theme/release/q and keeps `?sort=created` when set.
- `?release=abc&sort=bogus` mounts unfiltered, default sort, URL untouched.
- e2e: a set filter survives `page.reload()`; `goto("/BRD?theme=web-ui")`
  filters on first paint; the sort flow asserts the URL both ways.
- vitest, `just spa`, `just check`, Playwright green; testids unchanged;
  no Rust changes, no new deps.
