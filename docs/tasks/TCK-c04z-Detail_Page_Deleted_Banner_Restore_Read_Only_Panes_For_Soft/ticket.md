---
id: TCK-c04z

title: 'Detail page: deleted banner, restore, read-only panes for soft-deleted tickets'

status: done
closed: 2026-11-15T23:29:12Z
status_changed: 2026-11-15T23:29:12Z

theme: web-ui

release:

created: 2026-11-15T17:18:44Z

blocks: []

related: [TCK-wjqn]

parent:

rank:
---

# Description

## Problem (verified)
- `GET /api/projects/{CODE}/tasks/{id}` → `task::show_with` (crates/ticket/src/task/mod.rs:279) uses `require`, not `require_live`, so a tombstone answers 200 with `deleted: true` (mod.rs:315) and `ticket.deleted_at`. `TaskShowData.deleted` is already typed (spa/src/api/types.ts:163). `Detail.svelte` (2518 lines) never reads it, so a deep link renders a fully editable page.
- Server mutations do **not** refuse tombstones (`update_with`, desc/spec set, comments, links, assets all `require`). The read-only state is a UI guard, not an invariant.
- `/brief` and `/similar` use `require_live` (mod.rs:1649; brief.rs:44, embed/similar.rs:133, search.rs:326), so on a deleted ticket they 404 today. The result is that Copy brief stays disabled forever and SimilarPanel errors.
- Restore: `POST /api/projects/{CODE}/tasks/{id}/restore`, empty body (server/api.rs:105,1037). The SPA wrapper `taskRestore` (spa/src/api/tasks.ts:88) is used only by Board's Undo (Board.svelte:716). A not-deleted target is an error (mod.rs:1181).
- SSE: `restore_with`/`delete_with` emit `task` kind `restored`/`deleted` (mod.rs:1079,1197). The watcher synthesizes the same kinds for external CLI writes (server/events.rs:1097). The feed already invalidates `/api/tasks` on every task event (feed.svelte.ts:331-347), so the show query refetches. Live un-delete needs no new wiring, only rendering keyed on `show.data.deleted`.
- **Correction:** the draft asks for "who deleted it". There is no `deleted_by`: tickets carry only `deleted_at`, and history excludes tombstones. See the question below.

## Scope
In:
- the banner and Restore on the detail page (full page and the board peek, `embedded`);
- read-only panes while deleted;
- live transitions in both directions: restore *and* delete by another client while the page is open;
- the palette's detail-scope commands.

Out: server-side refusal of writes to tombstones (a CLI/API contract change; it would be its own ticket); `deleted_by` (schema); board/palette/search exclusion (unchanged; existing tests cover it).

## Design
`const isDeleted = $derived(show.data?.deleted === true)` in Detail.svelte. Everything below keys off it, so a refetch flips the page both ways.

**Banner** (top of `section.detail`, above the breadcrumb): `<div role="status" data-testid="detail-deleted">`. Copy: "Deleted <age> — this ticket is soft-deleted and read-only." The `<time data-testid="detail-deleted-at" title={absoluteStamp}>` shows the age. A primary `Restore` button (`data-testid="detail-restore"`) and the CLI line `ticket task <ID> restore` in a copyable `<code data-testid="detail-restore-cli">`, mirroring `render::deleted_banner`. Restore calls `taskRestore(ticketId)`, then `invalidate(/api/tasks/<id>)` + `invalidateTaskLists()`, then toasts `restored <ID>` and routes hints through the existing `showHints`. On error, refetch the show query. If it is no longer deleted (someone else restored it), the banner just disappears; otherwise toast the message. Disable the button while in flight. Also set `data-deleted` on `section.detail`.

**Read-only while deleted** (hidden, not merely disabled, unless noted):
- header: `header-status` renders as plain text; `title-edit` hidden and the title click inert; `copy-id` stays;
- toolbar: `editor-edit`, `copy-brief` hidden; the `e` and ⌘S shortcuts and `pasteAttach` are no-ops. When a pane is already editing as the delete arrives, `editor-save` is disabled; the draft stays in the existing localStorage crash guard (editor.svelte.ts:31) and Save re-enables on restore;
- `CommentableDoc`: new prop `readonly` hides the selection composer and the thread actions (`thread-close/reopen/edit/remove`); threads stay readable;
- Questions tab: hide `question-suggestion-approve`, `question-answer-text`/`-save`, `question-resolve`, `question-reopen`;
- sidebar: `meta-theme`, `meta-release`, `meta-assignee` as plain values. `RelationsPanel` gets `readonly`: no add/remove/picker/new-child/set-status, chips still navigate. `AssetsPanel` gets `readonly`: no upload, drop, caption edit or remove; thumbnails, lightbox and download stay;
- `SimilarPanel` is not rendered. The `brief` and similar queries are not mounted while deleted, so no 404s.

**Palette** (spa/src/lib/paletteCommands.svelte.ts:108): when `peekQuery(show).deleted`, drop `cmd-set-parent` and `cmd-new-child` and add `cmd-restore` ("Restore this ticket"), which uses the same call.

## Contract impact
- SPEC §7: add one bullet next to "Ticket editor". It says a deleted ticket's detail page shows the banner + Restore, all panes are read-only, the page follows `deleted`/`restored` live, and server writes are not refused. Bump SPEC to 0.9.16 with a changelog entry, plus a CHANGELOG line. §8 (init) needs nothing.
- No wire, CLI, golden, `MD_FMT_VERSION` or migration change. `spa/dist` is rebuilt by `just spa`; check the bundle budget.

## Tests
Unit (`spa/tests/detail.test.ts`, existing `apiFetch` mock with `deleted`/`deleted_at` made variable):
1. Mounted with `deleted: true`: the banner is visible with the CLI line; no `editor-edit`, `title-edit`, `copy-brief`, status `<select>`, relation add or asset input; `e` doesn't enter editing; `/brief` and `/similar` are never requested.
2. Restore: POST `/api/tasks/<id>/restore` with an empty body. The mock flips `deleted`, so the banner goes and `editor-edit` appears.
3. Live: start live, emit a `task`/`deleted` frame on the controllable SSE stream with the mock flipped, and the banner appears. Then a `restored` frame makes it go.
- Plus `readonly` cases in `relations.test.ts` and `assetsPanel.test.ts`, and a palette case in `paletteCommands.test.ts`.

E2E, new `spa/e2e/deleted.spec.ts`, with `useProject("DEL", seed)` (ticket with a desc, a comment, an open question and a related link):
1. `cli(["task","DEL-0001","delete"])`, then cold-load `${p.base}/DEL/t/DEL-0001` (via `r`). The banner shows; `editor-edit` and `title-edit` have count 0. Click `detail-restore`: the banner is hidden and `editor-edit` is visible; `cli --json task DEL-0001` reports `deleted:false`.
2. Live: with the page open on a live ticket, a CLI `delete` makes the banner appear and a CLI `restore` makes it go, with no reload. Use web-first `expect` auto-waits (no fixed waits; use `sseProbe` from helpers.ts if a sync point is needed).
3. The board doesn't list it while deleted (one assertion on `card(page,id)` count 0).

## Acceptance
All of the tests above pass. A manual check in the dev world (`ticket task KITE-… delete`, open the deep link) shows the banner and no write affordance; Restore brings the page back without a reload.

## Gates
`just check` (incl. SPA gates and bundle budget), `cargo test --features embeddings`, `just e2e` (Playwright, desktop + mobile).

## Risks / open points
- Detail.svelte is large. Thread one `readonly` boolean through, rather than scattering `isDeleted` checks; consider a single `{#if !isDeleted}` around each write cluster.
- The API still accepts writes, so a stale second tab can still write. That's acceptable for now and is noted in SPEC.
- Open question: whether "who deleted" is wanted. Default: show when only.


## Decision (q-d94qgb7, user, 2026-11-16)
Show only when it was deleted (`deleted_at`). No `deleted_by` column.
