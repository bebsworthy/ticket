---
id: TCK-thyp

title: 'Playwright shared fixture, hermetic env, no fixed waits'

status: backlog
closed:
status_changed: 2026-11-15T11:35:24Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: [TCK-wjqn]

related: []

parent: TCK-k2c1

rank: 6684672
---

# Description

## Problem
- ~13 specs copy the same beforeAll/afterAll (cli wrapper, health poll, SIGTERM wait), e.g. `board.spec.ts:56-129`, `editor.spec.ts:127-134`, `questions.spec.ts:144-151`.
- Spawned fixture servers pass `...process.env` through (`board.spec.ts:58,104`): run from an `eval "$(just dev-env)"` shell, every fixture project registers in the dev-world registry; `TICKET_PROJECT`/`TICKET_WORKTREE` leak.
- Fixed `waitForTimeout`s: `themes.spec.ts:367-497` (debounce checked at +80/+400 ms — a race), `questions.spec.ts:269,372,392,513,552,608`, `board.spec.ts:748`, `mobile.spec.ts:257,267`.
- CSS selectors where roles/testids fit: `.stext` (`questions.spec.ts:268,512`), `.md-render` (`smoke.spec.ts:84`), `.drag-ghost`.
- Mocked e2e duplicates of unit tests: 422 revert `board.spec.ts:286` vs `board.test.ts:514`; closed-collapse/badges overlap `board.test.ts:293,340`.
- `retries: 1` in CI hides flakes.

## Fix
- `e2e/fixture.ts`: worker-scoped `test.extend` → `{cli, cliRaw, base, ids, spawnProject(code, seed)}` with its own HOME/TICKET_REGISTRY/TICKET_EMBED_MODELS_DIR and scrubbed `TICKET_*`.
- `page.clock.install()` for debounces; `expect.poll` / request counters for "nothing happened".
- Page objects (`BoardPage.card(id)`, `DetailPage.editDesc()`), role queries for buttons.
- Drop the mocked duplicates (unit tests keep them).
- Reporter that fails (or at least lists) tests that passed only on retry.

## Acceptance
- No spec defines its own server spawn.
- `grep waitForTimeout spa/e2e` empty (or each justified).
- Running `just e2e` inside a dev-env shell leaves the dev registry untouched.
