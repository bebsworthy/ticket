---
id: TCK-4mks

title: SPA unit coverage gaps and shared fake API

status: done
closed: 2026-11-15T22:30:55Z
status_changed: 2026-11-15T22:30:55Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified; draft partly wrong)

- **Coverage claim corrected.** The draft listed several items as having "no unit or e2e coverage" that are in fact covered:
  - `ProjectSwitcher`, `ThemeToggle` and `QuestionsBadge` are mounted and asserted through `App` in `tests/routes.test.ts:348,443,611,648,724,771`. `project-switcher` and `theme-toggle` are also driven in e2e (`smoke`, `board`, `shell`, `mobile`).
  - `ShortcutHelp` opens and closes in e2e (`palette.spec.ts:148-155`), but its *content* is never asserted.
  - The History route has `e2e/history.spec.ts` (294 lines). Only its pure lib is unit-tested (`tests/history.test.ts`).
  - `relationsPicker.ts` is reached through `RelationsPanel` in `tests/relations.test.ts`, and `markdown/leaves.ts` through `render.ts`.

  The real gaps are **direct** tests of pure logic with many branches: `lib/relationsPicker.ts` (97 lines: `pickerExcluded`, `isSatisfiedBlocker`, `buildSuggestions`, `combinePickerEntries`, `moveActive`) and `lib/markdown/leaves.ts` (130 lines, `extractLeaves` + warnings). `relationsCommands.svelte.ts` (20 lines) and `newTicket.svelte.ts` (30 lines) are one-shot request/consume stores. Thin wrappers in `api/assets.ts`, `api/project.ts` and `api/registry.ts` have no direct test.
- **Hand-rolled fetch routers:** 15 test files call `vi.stubGlobal("fetch", …)` with their own router. `board.test.ts:104`, `bulk.test.ts:78` and `boardCommands.test.ts:54` are near-identical: the same `/api/events` stub, list and theme routes, and PATCH capture. They all already go through `apiUrl` (`tests/helpers.ts:104`).
- **jsdom navigation warnings: 4, located.** Three come from `board.test.ts:1075`, which loops over meta/ctrl/middle-clicks on a real card `<a href>` and lets the native default run. One comes from `routes.test.ts:686` (a ⌘-click on `nav-themes`). The tests assert `defaultPrevented === false` *after* dispatch, and then jsdom tries to navigate.
- **Shortcut map:** the sheet's rows are inline string arrays in `components/ShortcutHelp.svelte:20-47`, separate from the handlers (`Board.svelte:1236`, `Detail.svelte:563-610`, `Questions.svelte:162`, `lib/inboxKeys.ts`). Nothing ties a sheet row to working behavior.
- Monolith sizes are confirmed (`board.test.ts` 1382 lines, `commentDoc.test.ts` 1173, `detail.test.ts` 1088, `routes.test.ts` 1052). The full suite runs in about 6 s, so file size costs readability, not speed.

## Scope

- **In:** direct unit tests for `relationsPicker.ts` and `leaves.ts`. A shared `fakeApi`, with the three board-family files moved onto it. The navigation-warning fix plus a guard. The shortcut-sheet table test.
- **Out:**
  - Splitting the monolith files. It's churn with no coverage gain. Do it only when a file is touched for another reason.
  - Migrating the other 12 router files. Do it opportunistically.
  - Tests for the request/consume stores and thin `api/*` wrappers. Their callers already cover them.

## Design

1. **`tests/relationsPicker.test.ts`**: table tests per export. Cover self-exclusion, already-linked per kind, own-child exclusion for `parent`, tombstones, satisfied blockers (`done`/`canceled`), the suggestion merge and order, and `moveActive` wrap and empty list.
2. **`tests/leaves.test.ts`**: `extractLeaves` over text, inlineCode, fenced code, html and nested emphasis. Assert offsets map back to `doc` (`doc.slice(from,to)` equals the leaf source), plus the warnings path.
3. **`fakeApi`** in `tests/helpers.ts`:
   ```ts
   export interface FakeApi { calls: {method: string; path: string; body: string | null}[];
     tasks: Ticket[]; themes: Theme[]; patch: (id: string, body: unknown) => Response | null; }
   export function fakeApi(seed: { tasks?: Ticket[]; themes?: Theme[]; project?: string },
     overrides?: (url: ReturnType<typeof apiUrl>, init?: RequestInit) => Response | Promise<Response> | null): FakeApi;
   ```
   It installs itself with `vi.stubGlobal("fetch", …)`. It serves `/api/events` (a held `sseStream()`), `/api/projects`, list `/api/tasks?…` (status/theme/parent filters, `limit`), `GET/PATCH /api/tasks/<id>` (PATCH merges into `tasks` and bumps `revision`), and `/api/themes`. `overrides` runs first, for per-test failure modes like the 422 and stale writes. Migrate `boardCommands.test.ts` first (smallest), then `bulk`, then `board`. Each migration must keep the test count identical (`vitest run --reporter=json`, compare `numTotalTests`).
4. **Navigation fix:** add a helper `captureDefault(el, init)` in `tests/helpers.ts`. It adds a one-shot `window` bubble listener that records `event.defaultPrevented` and then calls `preventDefault()`, so the SPA's handlers have already run and jsdom never navigates. Use it at `board.test.ts:1075` and `routes.test.ts:686`. **Guard:** `tests/setup-dom.ts` wraps `console.error` and throws on `/Not implemented: navigation/`. Confirm first that vitest 4's jsdom environment routes jsdom's virtual console through `console.error`. If it doesn't, use jsdom `virtualConsole` options in `vite.config.ts` `test.environmentOptions`.
5. **Shortcut table:**
   - Move the three arrays to `lib/shortcuts.ts` as `{ id, scope: "board"|"questions"|"global", keys, description }[]`, and have `ShortcutHelp` render from it. The rendered text stays byte-identical, so the e2e is unaffected.
   - `tests/shortcuts.test.ts` holds a `drivers: Record<id, () => Promise<void>>` that performs each binding on a mounted Board, Questions or Detail (via `fakeApi` and the `App` harness) and asserts the effect. One check enforces `Object.keys(drivers)` equals `shortcuts.map(s => s.id)`, so a new sheet row without a driver fails.
   - Mouse-only rows (⌥-click, ⌘-click) assert the handler decision (selection, or `defaultPrevented` false).

## Contract impact

The SPA source changes (`lib/shortcuts.ts`, `ShortcutHelp.svelte`), so run `just spa` and commit the dist. The bundle-budget gate applies. No CLI, golden, SPEC or CI change.

## Acceptance criteria

- `npx vitest run 2>&1 | grep -c "Not implemented"` → 0, and reintroducing an unguarded modified click fails the suite.
- `relationsPicker.ts` and `leaves.ts` are each imported by a dedicated test file. Every export has at least one case.
- `board.test.ts`, `bulk.test.ts` and `boardCommands.test.ts` contain no `stubGlobal("fetch"`. Their test counts are unchanged.
- The shortcut exhaustiveness check exists, and deleting any driver fails it.
- `ShortcutHelp` renders from `lib/shortcuts.ts`. `palette.spec.ts:148` is still green.

## Gates

`just check` (tsc, svelte-check `--fail-on-warnings`, vitest, build, budget, dist determinism). `just e2e` (ShortcutHelp is touched).

## Risks / open points

- Some sheet rows describe compound behavior ("in the cursor's column, with the active theme filter"). Assert the core effect only, so drivers don't duplicate `board.test.ts`.
- A `console.error` throw inside a jsdom callback may surface as an unhandled error rather than a failure in the right test. That's still a red run, which is enough for a guard.
