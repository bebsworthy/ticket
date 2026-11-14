## Goal

The kanban's only lens is the six status columns, and a card face says nothing about how old a ticket is. Add a grouping toggle — status (default) | theme | release — plus a relative-age signal on every card, so staleness and theme/release spread are visible at a glance.

## Design

**In-column grouping (Linear idiom), not a swimlane matrix.** The six status columns never move; each column's body optionally partitions into small sections under a group header. A swimlane matrix would add a second grid axis, break the horizontal drag idiom, and tangle the closed group; sections keep every existing behavior (DnD targets, counts, truncation hints) intact.

- Model (`spa/src/lib/boardModel.ts`): `GroupMode = "none" | "theme" | "release"`, `TicketGroup { key, tickets }`; `Column` gains `groups: TicketGroup[] | null` while keeping its flat `tickets` list. `buildBoard` takes a trailing `group = "none"` param (backwards-compatible default — pre-TCK-0059 call sites unchanged). After the per-column sort, a stable partition yields NON-EMPTY groups: theme = alphabetical by slug, release = descending numeric, ungrouped (`""`) always last. Pinned invariant: `col.tickets === concat(col.groups)` when grouped — the sort survives within a group; the flat list follows render order.
- URL (TCK-n6vb idiom): `filters.group` rides `setFilter` → `?group=theme|release` ONLY when non-default; absence IS the default; parsing is lenient (`?group=bogus` → none, no URL rewrite on mount). The lens is per-session: URL-only, deliberately NO localStorage (unlike sort). It never enters `boardListQuery`/`boardListKey` — a view lens, never a fetch param (same guarantee as sort). "Clear filters" keeps it, as it keeps sort.
- UI (`Board.svelte`): a `group` select (`data-testid="group-select"`, options "no grouping" / "by theme" / "by release") beside sort. Grouped columns render per-group sections (`data-group`) under a small header — theme groups: colored dot + registry display name (rename-safe, falls back to the slug); release groups: `formatRelease`; ungrouped: "no theme" / "no release"; always the count. Chevron on each header collapses the group; ONE in-memory map keyed by group key applies ACROSS columns; collapsed groups render header only. Reactivity guard: `filters.group` is consumed only by the model derived — never inside the query-mount effect — so toggling never rebuilds a fetch.
- Traversal: the j/k cursor universe (`orderedIds`) walks grouped columns in group-render order and skips collapsed groups; the existing prune effect clears a buried cursor. DnD untouched: drop targets stay the status-keyed column sections (`data-drop`); group headers carry no `data-drop` and don't block the column hit area.

## Age chip

Every card renders `ageOf(ticket.created_at)` (the questions inbox rule: "just now" / m / h / d, date-only past a week) as plain muted text in the badges row — not a chip-button, hidden never — with the absolute `created_at` on the native `title` tooltip (house rule).

## Acceptance criteria

1. `?group=theme` / `?group=release` deep links group on first paint; the select round-trips the URL; `none` yields a bare `/<code>`; `?group=bogus` mounts leniently as none.
2. Grouped columns: alphabetical themes (dot + registry name) or descending releases (`R#`), ungrouped tail last, counts on every header, non-empty groups only, flat list === concat of groups.
3. Collapsing a group hides its cards in every column and removes them from j/k reachability (cursor prunes when buried).
4. Toggling group never rebuilds the list queries (no `group=` on the wire, cache keys unchanged).
5. Cards show a relative age with the absolute timestamp on hover; DnD, counts, truncation hints, closed group, and all existing data-testids unchanged.
6. vitest (boardModel / boardFilters / board) + Playwright board e2e green; zero Rust/server/wire changes.
