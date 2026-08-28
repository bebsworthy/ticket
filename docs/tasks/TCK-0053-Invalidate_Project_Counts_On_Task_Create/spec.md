## Goal

Creating a ticket leaves the project switcher stale: the board shows 16
while the switcher still reads "KITE · 15" (audit F9). The SSE invalidation
map covered every project-scoped query but not the registry/server-wide
queries feeding ProjectSwitcher's per-project counts.

## Fix

- `spa/src/events/feed.svelte.ts` (`applyInvalidation`, `case "task"`):
  `created` / `deleted` / `restored` task events additionally invalidate
  `/api/projects` and `/api/health` — the switcher's registry rows and
  Root's health picker both carry per-project ticket totals.
- `updated` (drags, status moves, edits) stays OUT of the sweep:
  `/api/projects` opens every registered project's DB to count, so a
  per-drag sweep is pure waste, and a status move never changes a total.
  The CLI-subprocess watcher synthesizes the same kind vocabulary
  (created/deleted/restored/updated), so the gate covers both event
  sources.
- `invalidate()` on a mounted query refetches immediately (the house
  pattern — no debounce); ProjectSwitcher is permanently mounted, so the
  count updates in place within the SSE budget.
- The module's invalidation-map doc comment names the new
  task → registry-counts edge.

## Acceptance criteria

- vitest: a `task` frame with kind `created` refetches `/api/projects` and
  `/api/health` probes and leaves `/api/themes` untouched; kind `updated`
  refetches neither registry query; `deleted` and `restored` sweep both.
- e2e: the board composer test captures the switcher at "BRD · 5" before
  submitting and asserts "BRD · 6" after the created card lands — no
  reload, within the suite's SSE budget.
- No Rust changes; every other event case is untouched.
