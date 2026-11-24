# View URLs and shared filters

## Router (`spa/src/lib/router.svelte.ts`)

- Routes `board`, `list`, `timeline`, `plan` at `/:code/<name>`. Second segments without a `-` never clash with the id alias.
- `current()` already replaces alias URLs; extend it, query and hash kept:
  - `/:code` → last view used. localStorage `ticket.spa.view.<code>`, default board, seeded once from `ticket.spa.board.<code>.view` (a JSON string). Storage may throw: fall back to board. `?parent=` from `RelationsPanel.svelte:541` and `?peek=` keep working.
  - `/:code/history` → `/:code/timeline`. This also covers old links in ticket text.
- Opening any of the four stores it as the last view.
- `Root.svelte`, the palette's "Switch project" and the switcher go to `/:code/<current view>` without filters (from Questions or Themes: the same page in the other project; from a ticket: its origin's view).

## Origin of a ticket page

- `router.push` to a `detail` route stores `{ from: { section, url } }` in the history entry: the current route's URL without `peek`; on a detail page, the current entry's `from`. Central, so no caller changes.
- **Pitfalls:** these write a `null` state and would drop it: `peek.svelte.ts` (`?decide=` on the ticket page, every push and replace), `Detail.svelte:174` (`router.replace` to the canonical id), `router.replace` itself. Preserve `history.state`.
- `navSection` reads it: the origin's section on a detail page, else the last view. Esc (`Detail.svelte:659`), the breadcrumb (`:1305`) and `newChild` (`:420`) use it. Shortcut row `detail-escape` is reworded.
- A reload and Back/Forward keep it (history state survives both); a new tab has none.

## Shared state (`lib/ticketViews.svelte.ts`, new)

- `{ code, shared: {q, theme, release, parent}, own: {board: {group}, timeline: {status, range, mode, sort, group, zoom, forecast}} }`; reset when the code changes. `viewHref(view)` builds `/:code/<view>?shared&own`.
- One shared parse/serialize; `boardFilters.ts` and `history.ts` keep only their own parameters. `group` stays per view (Board: none/theme; Timeline also parent). URL formats unchanged.
- Entering a view reads the URL (it wins, defaults included); changes `replaceState`. A popstate to another view re-reads; on the same view the live filters are re-asserted, as `peek.onPopState` does today.
- `boardCommands` (palette clear / theme filter) keep going through the same functions. The palette's `route.name === "board"` checks become board or list; clear and theme filter also work on Timeline.

## Host (`routes/TicketViews.svelte`, new)

- `App.svelte` keys on the project for the four views instead of on the route object, so the row and Board/List never remount between views. `Board.svelte` takes `view: "board" | "list"` as a prop; same component, so no refetch. Other routes keep `{#key route}`.
- `components/FilterBar.svelte`: find (`/` focuses it), theme, release, parent chip, count and Clear; a slot on the right for the view's options. Board/List: group. Timeline: status, range, zoom, **Display**.
- Theme options come from the registry (Timeline derives them from its rows today). Release options are the shown view's releases plus the active value: Board derives them from rows already filtered, and a `select` whose value has no option renders blank.
- Clear: the four shared filters; on Timeline also status, range and mode, as today. Never the view options.
- **Display** (Bits menu): mode, sort, group, forecast, legend. The trigger is marked when mode is not the default, since mode counts as a filter.
- New ticket and "New child" from anywhere but Board/List go to `viewHref(last of board/list)` first: the composer request is consumed only by a mounted Board, so a bare `/:code` that lands on Plan would strand it.

## Names

Labels, route, nav id (`nav-timeline`) and the palette say Timeline. The API (`/api/history`), `History.svelte`, `lib/history.ts` and the `history-*` test ids keep their names. New nav ids `nav-list`, `nav-timeline`; the other `nav-*` stay. Palette: "Go to list / timeline / plan" (plan is missing today).

## Tests

- Unit: router (new routes, both redirects, query and hash kept, storage failure), shared parse/serialize, `viewHref`, origin through push, peek and replace.
- Playwright: filters carried Board → Timeline → Board with Timeline options kept; Back restores that entry's filters; List by URL and reload; `/CODE?parent=` and `/CODE/history?range=`; Esc from a ticket opened on Timeline, after using its decide column, and after a reload; project switch keeps the view and drops filters; New ticket from Plan.
- Existing suites assert URLs in 23 files (`toHaveURL`, `location.pathname`) and load `/CODE`: those loads still work, the assertions need the view segment.

## Done when

- All of the above, with `just check` and `just e2e` green, initial JS ≤ 300 KB gzip.
- SPEC §7 (App shell, Project switcher, Routes, Kanban, Ticket editor, History timeline) with a version bump, CHANGELOG and ARCHITECTURE in the commit.
