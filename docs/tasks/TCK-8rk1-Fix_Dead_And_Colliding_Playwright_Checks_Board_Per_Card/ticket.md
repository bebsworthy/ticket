---
id: TCK-8rk1

title: 'Fix dead and colliding Playwright checks (board per-card regex, port 7889)'

status: done
closed: 2026-11-15T11:50:24Z
status_changed: 2026-11-15T11:50:24Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified)

1. **Dead N+1 guard.** `spa/e2e/board.spec.ts:136-150` collects per-card requests with `/^\/api\/tasks\/[^/]+/` (`:139`). Since TCK-nmah every SPA request is `/api/projects/<CODE>/…` (`spa/src/api/envelope.ts` `projectApiPath`), so `perCard` is always `[]` and `expect(perCard).toEqual([])` (`:150`) cannot fail. The comment at `:135` already names the right path; only the regex is stale. A grep of `spa/e2e` finds no other stale `/api/tasks` *matcher* (the `smoke.spec.ts:25,36` and `similar.spec.ts:38` hits are comments and error strings).
2. **Port collision.** `palette.spec.ts:35` (`TICKET_E2E_PALETTE_PORT ?? 7889`) and `themes.spec.ts:25` (`TICKET_E2E_THEMES_PORT ?? 7889`) default to the same port. `playwright.config.ts` sets no `workers`, so the default is half the CPUs; `fullyParallel: false` keeps tests inside a file on one worker but still spreads *files* across workers. Both files spawn `ticket serve --port 7889` in `beforeAll`, so they can run at once and one fails with a bind error. CI `retries: 1` (`playwright.config.ts:60`) hides it.
   Full map of fixed ports: 7879 (shared webServer), 7885 mobile, 7887 board, 7888 editor, **7889 palette + themes**, 7891 comments, 7892 plan, 7893 questions, 7894 similar, 7895 assets, 7896 shell, 7897 parents, 7898 history, 7899 stale. 7886 and 7890 are free. The `similar.spec.ts:109` comment ("unique among 7886-7893, 7895") is out of date.

## Scope

- **In:** fix the regex and prove the guard can fail. Give themes.spec its own default port. Fix the stale comment.
- **Out:** `--port 0` with startup-line parsing. That lands in TCK-thyp's shared fixture, which removes every per-spec port constant. Doing it here would mean restructuring 14 spawn sites twice.

## Design

- `board.spec.ts:139` → `if (/^\/api\/projects\/[^/]+\/tasks\/[^/?]+/.test(path)) perCard.push(path);`. The pathname has no query, and the `[^/?]` keeps the list route (`/tasks?…`) out. Note that `/tasks/<id>/…` sub-routes also match, which is correct: any per-ticket fetch on board load is a regression.
- Prove it bites (once, locally, not committed): in that test, add a `page.evaluate(() => fetch('/api/projects/BRD/tasks/' + id))` after `goto` and see the assertion fail. Record this in the commit message.
- `themes.spec.ts:25` default → `7890`. Update the `similar.spec.ts` comment to point at the port map (or drop the range claim).
- Add a temporary guard comment above each `const port =` line: "unique; see TCK-thyp". TCK-thyp deletes these lines.

## Contract impact

None. Test-only. No goldens, SPEC, CI yaml or justfile changes.

## Acceptance criteria

- With a forced per-card fetch, the board badge test fails. Without it, it passes.
- `grep -hoE '_PORT \?\? [0-9]+' spa/e2e/*.ts | sort | uniq -d` is empty.
- `just e2e --workers=4` green three runs in a row locally (port 7879 free; never touch 7878).

## Gates

`just e2e` (Playwright, SPA touched). `just check` for the SPA lint and type gates (`npm run check` covers e2e TS).

## Risks / open points

- Port constants stay fragile until TCK-thyp lands (any new spec can reuse one). That's acceptable as a stop-gap. TCK-thyp's acceptance removes them.
