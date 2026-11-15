---
id: TCK-0pk8

title: 'API error-status coverage: 413, unknown/cross project writes, plan routes, /similar'

status: done
closed: 2026-11-15T21:05:51Z
status_changed: 2026-11-15T21:05:51Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified 2026-11-15)

The router (`src/server/api.rs:81-201`) has 2 global routes plus 34 project-scoped `.route` entries. The draft's claims don't all hold:

| Draft claim | Reality |
|---|---|
| "413 for `MAX_BODY`" | There is **no 413**. `read_body` (`:355-365`) maps an over-cap body to `Invalid`, so it answers **422 `invalid`** "cannot read the request body". That is deliberate: `:72-75` says "never a raw axum 413", and SPEC §5/§7 sets the 16 MiB cap equal to the asset cap. Nothing tests either the boundary or the fact that axum's 2 MiB `DefaultBodyLimit` is *not* applied. |
| Unknown and cross-project writes untested | True. Only `GET /api/projects/NOPE/tasks` (`api.rs:1130`) and the cross-project `GET`s (`api.rs:1073-1087`) are checked. |
| 405 on nested routes | True. `serve.rs:379` covers 4 shallow paths only. |
| Plan routes lack 404/409/release | **Mostly false.** `plan_api.rs:151-201` covers the 409 re-claim, a 404 unknown stream on claim and next, 422 cycle, and a double release. Missing: release of a stream held by **another actor**, and 404 on release of an unknown stream. |
| `/similar` only `is_object() \|\| is_array()` | **False for the route.** `similar.rs:1291-1409` pins shape, `limit`, unknown query, bad `limit` and an unknown id. `api.rs:2129` is just the legacy-id smoke. Drop this item. |
| spec/append, reopen, asset caption/delete lack shape asserts | spec/append and reopen are in the parity matrix (`parity.rs` envelope-equal to the CLI, which is stronger). Asset caption is only exercised in `sse.rs:2093`. **`DELETE …/assets/{aid}` has no API test at all.** |
| Parity skips … | True. The matrix (`parity.rs:261-645`) has no claim/unclaim, desc append, delete/restore/purge, comment delete, link remove, theme delete, asset delete, board order (`ticket order` ↔ PATCH `position`) or `expect_revision` 409. `api.rs:2338 claim_routes_match_the_cli` never runs the CLI, so it's misnamed, not a stray parity test. `plan_api.rs:100` *is* real parity and can stay separate. |

## Scope

**In:**
- A route × error-status table.
- The body-cap boundary.
- Unknown and cross-project *writes*.
- Nested 405s.
- The two missing plan cases.
- Asset caption and delete response shapes.
- A parity-matrix extension.
- Renaming `claim_routes_match_the_cli`.

**Out:** `/similar` (already covered); SSE (TCK-96sw); new error kinds or status changes.

## Design

1. **Placement.** Add a new module `tests/api/errors.rs` in the `api` binary created by TCK-96sw. If this lands first, use a top-level `tests/api_errors.rs` that TCK-q9f7 moves later. It uses `common::learn` and `common::serve` (TCK-96sw), or `common::api` until those exist.
2. **Table test** `route_error_statuses`. Rows are `(method, path, body, expected_status, expected_code)` on one server with projects TCK + ALP and one seeded ticket per project.
   - **Unknown project:** POST tasks, PATCH task, PUT desc, POST comments, POST links, PUT plan and POST themes under `/api/projects/NOPE/…` → 404 `not-found`. The message names `NOPE`.
   - **Cross project:** PATCH, DELETE, PUT desc, POST comments and POST claim with ALP's id under `/api/projects/TCK/…` → 404. Then assert that ALP's ticket revision is unchanged and that TCK has no new rows (compare `dump_db` before and after).
   - **Nested 405s:** `PUT …/comments/{cid}`, `GET …/questions/{qid}/answer`, `GET /plan/streams/A/claim`, `POST /themes/{slug}`, `PUT …/assets/{aid}`, `GET …/restore` → 405 `method-not-allowed`. The message contains the method and the path.
   - **Unknown sub-ids:** a PATCH comment `c-zzzzzz`, a POST answer `q-zzzzzz`, a PATCH asset `a-zzzzzz`, a PATCH theme `nope` → 404.
   - **Plan:** release of an unknown stream → 404. Claim stream A via the CLI as actor `other`, then `POST …/release` from the server's actor gives 409 `conflict` (SPEC §4.7: "someone else's claim is a Conflict"), with the envelope equal to `ticket plan release A` run as the server actor.
3. **Coverage guard** `every_router_route_has_success_and_error_rows`:
   - Scan `src/server/api.rs` for `.route("…", get(…).post(…)…)` and build the `(method, template)` set.
   - Assert that each pair appears in this file's error table *and* in a `SUCCESS_ROUTES` const that lists the test that covers its 200, by test name. Example: `("DELETE", "/tasks/{id}/assets/{aid}", "asset_caption_and_delete_shapes")`.
   - A new route then fails the guard until someone adds it. Cheap, and it tracks drift.
4. **Body cap** `body_cap_is_16_mib_and_answers_422`:
   - An asset POST of exactly `16 * 1024 * 1024` bytes → 200.
   - A `PUT desc` with a 3 MiB JSON body → 200 (proves no 2 MiB axum default).
   - A `PUT desc` body of 16 MiB + 1 → 422 `invalid` "cannot read the request body", and the description is unchanged.
5. **Asset shapes** `asset_caption_and_delete_shapes`:
   - PATCH caption → 200 with `data.asset.caption` set, and `revision` unchanged.
   - DELETE → 200, after which GET bytes is 404 and the list is empty.
   - A second DELETE → 404.
6. **Parity extension** (`parity.rs` scenario, both worlds): add claim → unclaim, desc append, delete → restore, comment remove, link remove, theme delete, asset remove, board order (`order` / PATCH `position`), and to the invalid matrix a stale `expect_revision` (409 envelope equal). `assert_worlds_equal` must still pass after all of them. Purge stays in `api.rs` (its confirmation body has no CLI twin).
7. Rename `api.rs:2338` to `claim_routes_answer_200_409_and_unclaim`.

## Contract impact

None: no CLI, goldens, SPEC, CI or justfile changes. Tests only. If a row exposes a status that disagrees with SPEC §7, file a bug and don't "fix" the test.

## Acceptance criteria

- `every_router_route_has_success_and_error_rows` passes, and fails when a dummy `.route` is added.
- Every write the CLI and API share is in the `parity.rs` scenario. The list in the module doc is updated.
- The body-cap test pins 16 MiB → 200, 3 MiB → 200 and 16 MiB + 1 → 422.
- `DELETE …/assets/{aid}` has a direct API test.
- Cross-project write rows prove there is no side effect via a db dump diff.

## Gates

`just check`, `cargo test --features embeddings`.

## Risks / open points

- The 16 MiB bodies cost about 1 s each in debug over loopback, which is acceptable. Keep them in one test.
- The source-scan guard depends on the router's formatting. Keep the regex lenient, and fail with a clear message if it parses zero routes.
- Ordering: after TCK-96sw is preferred (the shared spawner and `learn`). Not blocking.
