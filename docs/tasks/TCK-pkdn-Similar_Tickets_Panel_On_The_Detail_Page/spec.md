## Goal

A "similar tickets" panel on the detail page so related work is discoverable before creating duplicates.

## Ground truth (verified against code)

- `GET /api/tasks/{id}/similar` ALREADY EXISTS in every build (api.rs:135, handler 1391-1425): embeddings builds return cosine-ranked rows `{id, score, title, theme, release, stale}`; default builds return a byte-pinned 501 (`crates/ticket/tests/similar_cli.rs:124-165`, deliberate TCK-zg3w contract). The SPA calls none of it.
- 422 on empty index / missing model / unknown id 404; stale index = 409 `ok:true` with warnings; `?limit=` rides `query_uint`.
- FTS core exists (`Store::search_fts`, title-boosted bm25) and the CLI's Shares explanation (`shares_cell`) is markdown-only today.
- Query-key choice is decisive: `/api/tasks/<id>/similar` is swept by every existing invalidation path (task events → `/api/tasks` prefix, own-ticket comment/question/link events, local saves' prefix sweep at Detail.svelte:240). A `/api/search?similar_to=` key would never invalidate — ruled out.

## Design (recommended: handler-level FTS fallback)

1. New `search::similar_fts_with(resolved, id, limit)` core in crates/ticket/src/search.rs: query = the ticket's own title, scope title, self excluded, limit default 5.
2. `task_similar` handler: try `similar_with`; on the Invalid "no index/no chunks/no model" class fall back to the FTS core. Response gains `data.engine: "fts" | "embeddings"`. 404 unknown id never falls back; 409 stale shape kept.
3. Add `shares` to embeddings row JSON so the panel can show the CLI's Shares cell without per-row taskShow calls.
4. CONTRACT CHANGE (the open question): this rewrites the byte-pinned 501 test at similar_cli.rs:124-165. Alternative (S, no Rust change): SPA catches 501/422 and falls back client-side to `search(title,"title",6)` minus self — keeps the 501, but bakes two score scales into the UI and ships a permanently-degraded default build.

**SPA**: `SimilarPanel.svelte` in the Detail sidebar between RelationsPanel and the sync disclosure (`<h2>similar</h2>` house style); row = id · title (+ score bar for embeddings, snippet for FTS — never mix scales); click navigates palette-style; empty → TCK-7t5y invitation; error → panel not rendered. Fetch on mount (gated on non-empty title); refreshes for free via the existing invalidation sweeps.

## Test plan

- Default-build Rust (the CI `just check` leg): rewritten fallback tests (200 + engine:"fts" + self absent); keep 404/405 assertions; new `similar_fts_with` core tests in tests/search.rs.
- Embeddings leg (ci.yml): existing route tests + one `engine:"embeddings"` assertion.
- SPA unit: rows render, self excluded, empty invitation, 501→panel-absent (fallback leg), click navigates. E2E: two tickets with overlapping titles → sibling shown (default build IS the absent-embeddings case).

## Risks (defaults)

FTS noise on generic titles → cap 5 rows, no score in FTS mode. Embeddings staleness after desc edits → show ⚠ + `ticket index build` hint, don't hide.

## Sizing

M full-stack (recommended) / S SPA-only (alternative), 3 commits, one SPEC §7 line.

## Open questions

Q1 (filed): handler-level FTS fallback (breaks the pinned 501, recommended) or SPA-only fallback (keeps 501)?
