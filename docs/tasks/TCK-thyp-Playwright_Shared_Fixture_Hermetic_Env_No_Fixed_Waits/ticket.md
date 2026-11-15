---
id: TCK-thyp

title: 'Playwright shared fixture, hermetic env, no fixed waits'

status: done
closed: 2026-11-15T21:47:06Z
status_changed: 2026-11-15T21:47:06Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: [TCK-dfx0, TCK-wjqn]

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified)

- **Copy-pasted server fixture.** 14 specs spawn their own `ticket serve`: assets, board, comments, editor, history, mobile, palette, parents, plan, questions, shell, similar, stale, themes. Each one repeats the same `bin`/`dist` constants, `cliRaw`/`cli` wrappers, a 30 s health poll, and a SIGTERM + 2 s wait (for example `board.spec.ts:36-127`). Each one has its own fixed port (`*_PORT ?? 78xx`, see TCK-8rk1).
- **Env leaks.** Every spawn passes `{ ...process.env, HOME: home }` (CLI) and `{ ...process.env, HOME: home, TICKET_SPA_DIR: dist }` (server). Example: `board.spec.ts:60,102`, and the same in 12 other files. Only `parents.spec.ts:60-63,90-93` and `shell.spec.ts:89` set `TICKET_REGISTRY`. The registry override wins over HOME (`project/registry.rs:114`). `just dev-env` exports `TICKET_REGISTRY`/`TICKET_EMBED_MODELS_DIR` (`scripts/dev-world.sh:26-31`). So `just e2e` run from a dev-env shell `init`s every fixture project into the dev-world registry. `TICKET_PROJECT`, `TICKET_WORKTREE` and `TICKET_ACTOR` also leak through. The shared webServer (`playwright.config.ts:45-53`) deletes only `TICKET_PROJECT`/`TICKET_WORKTREE`.
- **Fixed waits.** 19 `waitForTimeout` calls: `themes.spec.ts:367,375,377,392,411,421,429,447,497`, `questions.spec.ts:269,372,392,513,552,608`, `board.spec.ts:748`, `mobile.spec.ts:257,267`. The debounce test at `themes.spec.ts:373-378` is a real race: it asserts 0 requests at +80 ms and 2 at +480 ms against a 200 ms debounce. Most of the rest are "nothing happened" checks after a declined dialog or a click on suggestion text.
- **CSS selectors where a testid or role fits:** `.stext` (`questions.spec.ts:268,512`), `.md-render` (`smoke.spec.ts:86-87`, `editor.spec.ts:188`, `comments.spec.ts:316,470-471,504,562,661`, `assets.spec.ts:158,164`), `.drag-ghost` (`board.spec.ts:227,244,747`, `mobile.spec.ts:147-162`), `.card.picked`, `.columns`, `.switcher .sr`.
- **`retries: 1` in CI** (`playwright.config.ts:60`) passes flaky tests silently. Playwright 1.62.1 is installed, so `failOnFlakyTests` is available.
- **Correction to the draft:** the "mocked duplicates" are not duplicates. `board.spec.ts:284` reverts a 422 on a *pointer drag*, while `board.test.ts:514` uses the *menu* path. jsdom cannot drive the drag, so this e2e is the only drag-revert coverage. Keep it. The closed-group e2e (`:166`) checks persistence across a real reload. Keep that too. Dropped from scope.

## Scope

- **In:** shared fixture module, env scrub, port 0, migrating all 14 specs, removing or justifying fixed waits, testids for the CSS hooks above, `failOnFlakyTests`.
- **Out:** page objects beyond 3–4 helpers (they grow later with TCK-wjqn). Test deletions. The release-binary leg (TCK-dfx0), though the fixture provides its hooks.

## Design

New `spa/e2e/fixture.ts`:

```ts
export const BIN: string;      // $TICKET_E2E_BIN ?? <repo>/target/debug/ticket
export const SPA_DIR: string | null; // null when $TICKET_E2E_EMBEDDED=1 (TCK-dfx0)
export function hermeticEnv(world: string, extra?: Record<string,string>): NodeJS.ProcessEnv;
  // process.env minus every TICKET_* key, + HOME/TICKET_REGISTRY/TICKET_EMBED_MODELS_DIR under world,
  // + TICKET_SPA_DIR when SPA_DIR, + GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export interface Project {
  base: string; code: string; dir: string; ids: Ids; r(text: string): string;
  cli(args: string[], o?: {input?: string; json?: boolean}): string; cliRaw(...): string;
  restart(): Promise<void>; // SIGTERM, then respawn on the SAME port (TCK-wjqn server-restart)
}
export function useProject(code: string, seed: (p: Project) => void | Promise<void>,
  opts?: { serve?: boolean; env?: Record<string,string> }): Project; // registers beforeAll/afterAll in the calling describe
```

- `useProject` returns a handle that `beforeAll` fills in. It makes a temp world, runs `init`, runs `seed`, then spawns `serve --port 0 --no-open`. It reads stderr line 1 (`ticket serve · <CODE> · http://127.0.0.1:<port>`, the same parse as `crates/ticket/tests/serve.rs:118-130`), drains both pipes, and polls `/api/health`. `afterAll` sends SIGTERM, waits for exit (2 s timeout) and removes the world. A describe-level hook is used rather than `test.extend`: the specs already use serial `describe` + `beforeAll`, and a worker-scoped fixture would share one project across files.
- Port 0 retires every `*_PORT` constant and its env var. `restart()` respawns with the previously bound port. The race window is tiny and loopback-only.
- `playwright.config.ts`: use `hermeticEnv` for webServer. Add `failOnFlakyTests: !!process.env.CI`, and keep `retries: 1` so the flake is reported with its trace.
- Migration order, one commit per step, `just e2e` green after each: (1) fixture + board.spec. (2) the remaining 13 specs mechanically. (3) waits. (4) selectors.
- Waits: themes debounce → `page.clock.install()` before `goto`, then `clock.runFor(150)` → expect 0, then `runFor(100)` → `expect.poll(count).toBe(2)`. "Nothing happened" waits → a request counter on the mutating route plus a positive sync point. For example, after the declined dialog, run a cheap follow-up action whose effect you await, then assert the counter is 0. Anything that can't be converted keeps the wait with `// wait-ok: <reason>`.
- Testids: `question-suggestion-text` (Questions/inbox `.stext`), `md-render` on `MarkdownView`'s root, `drag-ghost`. These need SPA source edits, so run `just spa` and commit the dist.

## Contract impact

None for the CLI/goldens. SPA dist is rebuilt (testid attributes only). No SPEC change. `docs/CONVENTIONS.md:215` (the port 7879 note) gains a line: "fixture specs use `useProject` (port 0, scrubbed env)".

## Acceptance criteria

- `grep -l 'spawn(' spa/e2e/*.spec.ts` is empty, and so is `grep '_PORT' spa/e2e`.
- `grep -n waitForTimeout spa/e2e` returns only lines carrying `wait-ok:`.
- From an `eval "$(just dev-env)"` shell, `just e2e` leaves `target/dev-world/registry` byte-identical (compare its sha before and after).
- `just e2e --workers=4` green three runs in a row.
- `failOnFlakyTests` is set for CI.

## Gates

`just check` (SPA gates, dist determinism), `just e2e`.

## Risks / open points

- `page.clock` also fakes the SSE retry and fallback-poll timers. Only install it in the debounce tests.
- No spec calls git directly (grep shows none). If a binary path shells out to git, `GIT_CONFIG_GLOBAL=/dev/null` removes the user's identity, so the fixture should set `GIT_AUTHOR_*`/`GIT_COMMITTER_*` defaults. Drop the git vars if nothing needs them.
- `md-render` is a class set imperatively in `MarkdownView.svelte:39` (`span.className`). Add the testid on the component root instead of on generated nodes.
- Blocks TCK-wjqn (uses `restart()`) and TCK-dfx0 (uses `BIN`/`SPA_DIR`).
