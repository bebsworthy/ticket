---
id: TCK-wjqn

title: Playwright golden-path journey smoke + missing resilience smokes

status: done
closed: 2026-11-15T22:10:54Z
status_changed: 2026-11-15T22:10:54Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: [TCK-c04z, TCK-dfx0]

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified)

`spa/e2e/smoke.spec.ts` has four read-only checks on the shared KITE world. Its sync 409 is a `page.route` mock (`:95`). Cross-surface live updates are tested, but in pieces: `board.spec.ts:338` (two tabs + CLI move), `editor.spec.ts:199`, `questions.spec.ts:193`, `stale.spec.ts:160`. No spec walks a whole user journey against the real server. A grep of `spa/e2e` confirms these have no browser test:

- SSE recovery after a server restart. The feed retries after 3 s (`events/feed.svelte.ts:133`) and resumes with `Last-Event-ID`. Event ids persist across restarts (`server/events.rs:76-79`) but the 1000-entry ring does not, so the reconnect gets a forced reconcile or `gap` and a refetch. The `feed-paused` banner (`App.svelte:237`) shows meanwhile.
- A failed write followed by recovery. No `setOffline`/`route.abort` exists anywhere. **Correction:** there is no offline write queue. `lib/writeQueue.ts` only serializes writes per ticket, and "a failed write never blocks the queue". The behavior to pin: a failed write shows a toast and reverts, and the *next* write on the same ticket succeeds.
- A live project switch with SSE connected (the old `/api/projects/A/events` stream closes, and no A events reach B's view).
- A deep link to an unknown ticket (`detail-error`). **Soft-deleted ticket:** `Detail.svelte` never reads `deleted`. A deep link renders the tombstone as a normal, editable page with no testid to assert on. That's a product gap, not just a test gap (question filed).
- Bulk ops other than status. **Correction:** there is no bulk delete. The bulk bar has `bulk-status`, `bulk-theme`, `bulk-release` and `bulk-clear` (`routes/Board.svelte:1795-1850`). e2e covers only `bulk-status` (`board.spec.ts:651`).

## Scope

- **In:** `e2e/journey.spec.ts` and `e2e/resilience.spec.ts`, built on TCK-thyp's `useProject`. Move `selectInPreview` (`comments.spec.ts:77`) and the pointer-drag helper (`board.spec.ts:301-306`) into `e2e/helpers.ts`.
- **Out:** a deleted-ticket banner or read-only mode (that needs a feature ticket; see the question). Bulk delete (no such feature).

## Design — journey (serial, one `useProject("JRN")`, seed: 2 tickets, theme `web-ui`)

| # | Step | Relies on |
|---|---|---|
| 1 | `goto /JRN` | `board`, `board-column[data-status]`, `ticket-card[data-id]` |
| 2 | Create a ticket from the composer, learn its id from the API (`ids.learn`) | `nav-new-ticket`, `ticket-composer`, `composer-title`, Enter |
| 3 | Open the card, then "Open full page" | `ticket-card`, `peek`, `peek-full`, `detail`, `detail-title` |
| 4 | Edit the description, save with ⌘S | `tab-desc`, `editor-edit` (or `e`), `editor-source`, `ControlOrMeta+s` (`Detail.svelte:563`), `editor-save` disabled, `editor-read` |
| 5 | Comment on a range of the saved text | `commentable-doc`, `comment-action`, `comment-composer-text`, `comment-composer-save`, `comment-thread` |
| 6 | CLI `question add`, then answer in the UI | `tab-questions`, `question-card[data-qid]`, `question-answer-text`, `question-answer-save`, `question-answer` |
| 7 | Back to the board, drag the card to `doing` | `[data-status="doing"] [data-id]`, drag helper |
| 8 | ⌘K, search the title, Enter jumps | `palette-input`, `palette-result[data-id]`, `detail` |
| 9 | CLI `task X move done` shows up live | `status-badge` / `header-status` value, no reload |
| 10 | Read back: `cli --json task X` → `ticket.description`, `ticket.status`, `comments[]` (range + text); `cli --json task X question list` → answer | the CLI JSON shape (verified: `data.ticket`, `data.comments`) |

Budget: < 60 s total. Each step's assertion uses `expect` auto-wait with no fixed waits.

## Design — resilience (one file, serial unless noted)

- **restart:** board open → `project.restart()` → expect `feed-paused` visible → CLI move while the server is down or just back → card moves without a reload, and `feed-paused` is hidden within 10 s.
- **failed write → recovery:** detail page, `page.route('**/api/projects/*/tasks/X', r => r.abort())` on PATCH, change `header-status` → `editor-toast`/revert asserted → `unroute` → the same change succeeds → CLI reads the new status.
- **live switch:** two projects (`useProject` twice in one registry; needs an `opts.registry` share), record `request`/`requestfinished`/`requestfailed` for `/events`, switch via `project-switcher` → A's stream ends and B's opens. A CLI move in A causes no refetch in B (request counter).
- **unknown id deep link:** `goto /JRN/t/JRN-zzzz` → `detail-error` visible, shell (`project-switcher`) intact.
- **bulk theme + release:** select 2 cards with `x`, pick `bulk-theme` and `bulk-release` options, `bulk-progress` completes, and the CLI confirms both tickets.

Prove each one bites once (for example: drop the gap refetch, swallow the toast) and note it in the commit.

## Missing testids / hooks

None needed for the journey or the four resilience specs above; everything in the table exists today. Needed only for the deleted-ticket case: a `detail-deleted` marker (blocked on the question). `useProject` needs `restart()` and a shared-registry option (add both in TCK-thyp).

## Contract impact

None (test-only). `docs/ARCHITECTURE.md` §6 test layout gains a line for `journey`/`resilience`.

## Acceptance criteria

- Journey green in CI in < 60 s (Playwright `test.setTimeout(60_000)` on the describe).
- Each resilience spec fails once when its behavior is deliberately broken (recorded in the commit message).
- No `waitForTimeout` and no CSS selectors in the new files.

## Gates

`just check`, `just e2e` (three local runs with `--workers=4`).

## Risks / open points

- Blocked by TCK-thyp. The release leg of TCK-dfx0 reuses this journey.
- The restart test waits for the 3 s retry. Keep `expect` timeouts ≥ 10 s.
- **Default for the question:** test only the unknown-id deep link now, and file a separate feature ticket for deleted-ticket rendering.
