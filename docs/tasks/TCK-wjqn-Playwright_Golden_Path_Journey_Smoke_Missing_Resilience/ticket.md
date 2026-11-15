---
id: TCK-wjqn

title: Playwright golden-path journey smoke + missing resilience smokes

status: backlog
closed:
status_changed: 2026-11-15T11:35:24Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: [TCK-dfx0]

parent: TCK-k2c1

rank: 6750208
---

# Description

## Problem
`spa/e2e/smoke.spec.ts` is four read-only checks (its 409 is a route mock, `:95`). Cross-surface live updates are tested but scattered (`board.spec.ts` two-tab, `editor.spec.ts:199`, `questions.spec.ts:193`, `stale.spec.ts:160`). Nothing walks a whole user journey, and these are untested in a browser: SSE reconnect after server restart (gap → refetch), offline / rejected writes + write-queue recovery (no `setOffline`/`route.abort` anywhere), live project switching with SSE connected (old feed closed, no foreign events), cold deep link to a soft-deleted / unknown ticket, bulk ops beyond status move (theme, delete).

## Fix
`e2e/journey.spec.ts`, serial, on a spawned project: open board → create via composer → edit description (⌘S) → drag to doing → comment on a range → answer a CLI-asked question → ⌘K search & jump → CLI `move` appears live → `ticket --json task X` reads back every UI write. Plus one spec each: server restart mid-session, offline write → recovery, two-project live switch, deleted-ticket deep link, bulk theme/delete.

## Acceptance
- Journey spec green in CI and < 60 s.
- Each resilience scenario has a spec that fails if the behavior regresses (verify by breaking it once).
