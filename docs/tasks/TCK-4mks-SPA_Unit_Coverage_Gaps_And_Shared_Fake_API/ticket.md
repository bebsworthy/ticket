---
id: TCK-4mks

title: SPA unit coverage gaps and shared fake API

status: backlog
closed:
status_changed: 2026-11-15T11:35:24Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: []

parent: TCK-k2c1

rank: 6946816
---

# Description

## Problem
- No unit or e2e coverage: `ProjectSwitcher`, `ShortcutHelp`, `ThemeToggle`, `QuestionsBadge`, `lib/relationsPicker.ts`, `lib/relationsCommands.svelte.ts`, `lib/markdown/leaves.ts`, History route as a component.
- Hand-rolled fetch routers per file: `board.test.ts:104`, `bulk.test.ts:78`, `boardCommands.test.ts:54`.
- `board.test.ts` (1382 lines), `commentDoc.test.ts`, `detail.test.ts` (~1.1k each) are monoliths.
- Vitest logs 4 jsdom "navigation to another Document" warnings — some test clicks a real href.
- Full keyboard-shortcut map untested beyond the help sheet (`palette.spec.ts:148`).

## Fix
`fakeApi({tasks, themes, …})` in `spa/tests/helpers.ts`; unit tests for the listed modules/components; split the big files per describe; fix the navigation warning (prevent default / stub location); one table test asserting every registered shortcut does what the help sheet claims.

## Acceptance
- Every `spa/src/lib` module and top-level component has at least one test.
- `npm test` emits no jsdom navigation warnings.
