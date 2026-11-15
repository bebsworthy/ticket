# Project in the API path: `/api/projects/{CODE}/…`, no header, no default-project fallback

Decision of record: q-h5xb1tc (the user rejected the query-param / header-precedence options). The project is part of every project-scoped URL. The `X-Ticket-Project` header and the silent fallback to the server's primary project are removed.

## Problem

The API picks the project from the `X-Ticket-Project` header and, when the header is absent, silently answers from the **primary** project, the one `ticket serve` was started in. Anything that cannot send a custom header lands on the wrong project: an `<img src>`, an `<a href>` / new tab, a bookmark, a pasted URL, `curl`. The reported symptom is that on `/TCK/t/TCK-7v8m`, opening an asset answers `not-found: ticket TCK-7v8m not found in project BRL`. If ids ever collided, it would serve another project's data. The header model makes every non-`request()` URL a latent wrong-project bug.

## Root cause

- `project_code(headers)` (`crates/ticket/src/server/api.rs:256`) is the only selector. `run_core` (`api.rs:279-280`) and the SSE endpoint (`server/events.rs:2086-2090`) pass it to `AppState::project` (`server/mod.rs:135-147`), which returns the **primary** on `None` or empty.
- All routes are flat under `/api` (`api_router`, `api.rs:80-187`, mounted at `server/mod.rs:120`).
- The SPA adds the header in `request()` (`spa/src/api/envelope.ts:108`), the raw upload (`spa/src/api/assets.ts:40`) and the SSE fetch (`spa/src/events/feed.svelte.ts:247`). Browser-loaded URLs (`assetBytesUrl`, `spa/src/api/assets.ts:16-18`; the markdown asset map, `spa/src/routes/Detail.svelte:140-146`) cannot carry the header.

## Route shape

**Global (unchanged path):**
- `GET /api/projects`: the registry listing (`projects_list`, `api.rs:537`). It currently goes through `run_core` with the header, but ignores the project. Make it not resolve one at all.
- `GET /api/health`: becomes **global**. Today it reports the *selected* project's identity, counts and schema (`api.rs:512-533`). The new body is `{versions: {app, md_fmt}}` plus `served: <boot project code>`. `served` is informational only (the CLI's `ticket serve` banner); no route uses it as a default. The SPA does not call `health()` today (`spa/src/api/registry.ts:72` has no caller).

No other route is genuinely global. Every other route in `api_router` touches one project's store.

**Project-scoped, all under `/api/projects/{CODE}`:**
- `GET /api/projects/{CODE}`: the project identity and counts that health used to return (`project, root, task_dir, tickets, themes, schema`).
- `tasks` and everything under `tasks/{id}/…`: desc/spec (+append), restore, claim/unclaim, comments, questions (+approve/answer/resolve/reopen), links, assets (+`{aid}` bytes), chain, brief, similar.
- `history`, `questions` (the inbox), `themes` (+`{slug}`), `plan` (+`streams/{name}/claim|release|next`), `search`, `sync`, and `events` (SSE).

**Implementation:** `Router::new().route("/health", …).route("/projects", …).nest("/projects/{code}", project_router())`, where `project_router()` is today's route table minus health/projects. Resolve `{code}` once, in a single extractor `ProjectPath(Arc<Mutex<ResolvedProject>>)` (a `FromRequestParts` impl that reads the `code` path param and calls `AppState::project(code)`). `run_core` and `events_endpoint` take that handle instead of `HeaderMap`. `project_code` is deleted.

`AppState::project(&str)` takes a **required** code (no `Option`, no primary fast path by absence; the primary stays in the cache, keyed by its code). Rules:
- An unknown code is a `404 not-found` naming it ("no registered project `XYZ`").
- A code is matched case-insensitively and canonicalized to upper case, like CLI `--project`.
- An empty code is impossible by routing.

**Old unprefixed routes** (`/api/tasks`, `/api/events`, …) are no longer routed. They hit the existing `route_not_found` fallback (`api.rs:184`). Its message gains a hint: "project routes live under /api/projects/{CODE}/". They are never answered from the primary. **No default-project fallback remains anywhere in the API.** A stray `X-Ticket-Project` header is ignored (it selects nothing). Optionally, a request that carries it could get a `400` saying the header is gone; not proposed, since ignoring it is harmless once nothing defaults.

**Ids must match the path's project (strict):** `/api/projects/TCK/tasks/BRL-xxxx` is a **404** ("ticket BRL-xxxx not found in project TCK"). This is what the cores already do when an id is resolved against the wrong store (`Store::resolve_ticket_id` → NotFound, the exact message in the bug report). No cross-project inference and no redirect; the API test pins it. Legacy alias ids (`TCK-0042`) resolve as today within their own project.

**No back-compat layer.** The JSON API is not a frozen contract like the CLI (SPEC §6); its only client is the embedded SPA, which ships in the same binary and changes in the same commit. Old tabs from a previous binary will fail loudly with a clear 404 and work after a reload.

## SPA changes

- `spa/src/api/envelope.ts`: `request(method, path, body)` keeps taking the **project-relative** path the call sites pass today (`/api/tasks/…`). It rewrites it to `/api/projects/${encodeURIComponent(code)}/…` using `getActiveProject()`, and stops setting the header (`:108`). Global paths (`/api/projects`, `/api/health`) pass through unchanged. A project-scoped call with no active project is a programming error: throw instead of sending a projectless request. Alternative: move every builder in `spa/src/api/*.ts` to take `code` explicitly. The single rewrite point is smaller and keeps call sites unchanged; the implementer's choice, as long as one function owns the prefix.
- `spa/src/api/project.ts`: drop the header wording. `getActiveProject()` stays the source.
- `spa/src/api/assets.ts`: `assetBytesUrl(ticket, aid)` builds the prefixed path. The raw upload (`:40-45`) uses the prefixed path, with no header.
- `spa/src/events/feed.svelte.ts:247-250`: fetch `/api/projects/${code}/events`, with no project header (`Last-Event-ID` stays).
- `spa/src/routes/Detail.svelte:140-146`: build the markdown asset map with `assetBytesUrl` (one builder).
- `spa/src/state/queries.svelte.ts`: query keys still go through `projectKey(code, path)`. Keep it; the comment at `:8-14` loses the header wording.
- Rebuild `spa/dist` (`just spa`) and commit it (byte-deterministic). The initial-JS budget is unaffected.

### Audit: URLs the browser loads without `request()` (these become the builders to switch)

| Where | What | Action |
|---|---|---|
| `spa/src/components/AssetsPanel.svelte:178` | thumbnail `<img src=assetBytesUrl>` | fixed by `assetBytesUrl` |
| `AssetsPanel.svelte:183` | file row `<a href download>` | fixed by `assetBytesUrl` |
| `AssetsPanel.svelte:273` | lightbox `<img src>` | fixed by `assetBytesUrl` |
| `AssetsPanel.svelte:275` | lightbox "Open in new tab" `<a href>` | fixed by `assetBytesUrl` (the reported bug) |
| `spa/src/routes/Detail.svelte:144` → `spa/src/lib/markdown/render.ts:164-178` | `![…](assets/<name>)` rewritten to the byte route | switch the map to `assetBytesUrl` |
| `spa/src/lib/markdown/render.ts:140-150` | `[…](assets/<name>)` **links** | not rewritten today (broken on every project, see q-a513ak4). If folded in, rewrite through the same map |
| `spa/src/api/assets.ts:45` | upload `fetch` | prefixed path, no header |
| `spa/src/events/feed.svelte.ts:250` | SSE `fetch` | prefixed path, no header |
| `spa/src/api/envelope.ts:113` | every `request()` (incl. Copy brief, `routes/Board.svelte:673`, `routes/Detail.svelte:370`) | the prefix rewrite |
| SPA app `href`s (`/<CODE>/…`): `App.svelte`, `routes/*`, `RelationsPanel.svelte:526`, `lib/paletteCommands.svelte.ts:117` | app routes | none (already project-in-path) |

## Contract impact

- **SPEC §7**: add a "Routes and project selection" paragraph (global `health`/`projects`; everything else under `/api/projects/{CODE}/`; unknown code 404; strict id/project match; no header, no default). Rewrite every route mention in §7 to the new shape: Stale writes, Assets, Questions inbox, Command palette `search`, Similar, Agent briefing, the SSE/cross-process paragraph `/api/events`, sync, plan. Also check §10 and any other `/api/` mention (`grep -n "/api/" docs/SPEC.md`). SPEC changelog entry: "the JSON API is not a compatibility surface; the embedded SPA is its only client".
- **ARCHITECTURE** §3 "Serve and live updates" (project selection) and §5 (the HTTP 409 note is unchanged); `server/mod.rs:71-80` and the `api.rs` module docs.
- **CHANGELOG** line (breaking for anyone scripting the API with `curl`).
- CLI tree, CLI markdown, goldens, `MD_FMT_VERSION`: **none**. Schema: none.

## Test plan

- **Rust API suites move to the prefixed paths:**
  - `crates/ticket/tests/api.rs` (~204 `/api/` sites), `sse.rs` (~43), `parity.rs` (~41), `plan_api.rs` (~21), `serve.rs` (~9), and the helpers in `tests/common/` (the request builder should take the code, so call sites read `api.get(code, "/tasks")`).
  - Remove every `X-Ticket-Project` use (`tests/api.rs`, `tests/sse.rs`). Replace `x_ticket_project_header_selects_and_opens_registry_projects` (`tests/api.rs:901`) with a path-selection test.
- **Two-project server test** (new, in `tests/api.rs`). The server boots in project TCK; project ALP is registered and holds a ticket with a PNG asset.
  - `GET /api/projects/ALP/tasks/ALP-…/assets/{aid}` with **no headers at all** (the `<img>` case) → 200, `image/png`, the right bytes, `ETag`.
  - `GET /api/projects/TCK/tasks/ALP-…` → 404, which pins the strict id/project match.
  - `GET /api/projects/NOPE/tasks` → 404 naming `NOPE`; lower-case `/api/projects/alp/tasks` → 200.
  - `GET /api/tasks` (old path) → 404 with the "/api/projects/{CODE}/" hint, never TCK's data.
  - `GET /api/projects/ALP/tasks` with `X-Ticket-Project: TCK` → ALP's data (the header is ignored).
  - `GET /api/health` → the global shape; `GET /api/projects/ALP` → ALP's identity and counts.
- **SSE:** `/api/projects/ALP/events` streams ALP's events only; a write in TCK produces no frame on it. Port the existing multi-project SSE test.
- **SPA unit (vitest):**
  - `request()` rewrites project paths and leaves global paths alone;
  - `assetBytesUrl` builds `/api/projects/<CODE>/…`;
  - the markdown renderer uses it;
  - the SSE feed URL includes the code;
  - no request sets `X-Ticket-Project` (grep-level assertion in the envelope test).
- **Playwright:**
  - update every `page.route("**/api/…")` mock and every direct `request.get("/api/…")` in `spa/e2e/*.spec.ts`: board 14, comments 6, smoke 5, similar 4, themes 4 (incl. the explicit `X-Ticket-Project` headers at `themes.spec.ts:188,350`), assets 3, editor 3, questions 3, stale 3, palette 2, shell 2, and 1 each in history, mobile, plan, parents. Patterns like `**/api/projects/*/tasks/**` keep mocks project-agnostic.
  - new e2e (`assets.spec.ts`): the server is primary on project A, with project B registered holding a PNG asset. Open `/B/t/<id>`. The thumbnail loads (`naturalWidth > 0`). "Open in new tab" opens a popup answering 200 `image/png`. An embedded `![](assets/probe.png)` in B's description renders.
- `just e2e`, `just check`, `cargo test --features embeddings` green.

## Done criteria

- No API route answers from a project the URL did not name. `X-Ticket-Project` appears nowhere in `crates/ticket/src` or `spa/src` (grep).
- Every row of the audit table works on a non-primary project. The two-project server test and the new e2e pass.
- SPEC §7, ARCHITECTURE and CHANGELOG updated in the same commit. `spa/dist` rebuilt. All gates green (incl. Playwright).
- q-h5xb1tc resolved by the implementer. q-hksg7mh (id-prefix inference) is moot under this design: resolve it as superseded with a note. q-a513ak4 (markdown asset links) still decides whether `render.ts:140` is fixed here.
