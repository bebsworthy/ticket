---
id: TCK-0pk8

title: 'API error-status coverage: 413, unknown/cross project writes, plan routes, /similar'

status: backlog
closed:
status_changed: 2026-11-15T11:35:24Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: []

parent: TCK-k2c1

rank: 6619136
---

# Description

## Problem
From the router (`server/api.rs:83-201`), untested responses:
- 413 for `MAX_BODY` (`server/api.rs:75`).
- Writes to an unknown project (`POST /api/projects/NOPE/tasks`) and cross-project writes (`PATCH /api/projects/TCK/tasks/ALP-0001`); only GET is checked (`api.rs:1054`).
- 405 on nested project routes (`serve.rs:379` covers a few).
- Plan routes only via the CLI-vs-API diff (`plan_api.rs`): no 404 unknown stream, 409 double claim, release-not-held.
- `/similar` only asserted `is_object() || is_array()` (`api.rs:2129`).
- `spec/append`, `questions/{qid}/reopen`, asset caption/delete covered only through parity/SSE without response-shape asserts.
- Parity matrix (`parity.rs:261`) skips claim/unclaim, order set, plan, delete/purge, comment edit/remove, link remove, `expect_revision`; `api.rs:2338` and `plan_api.rs:100` are parity tests living outside it.

## Fix
A route × status table test (method, path, body, expected status, error.code), plus response-shape asserts for the routes above; fold the stray parity tests into `parity.rs` and extend its matrix.

## Acceptance
- Every route in the router has at least one success and one error-status test.
- Parity covers every write the CLI and API share.
