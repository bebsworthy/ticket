//! The `server` test binary (TCK-96sw, TCK-q9f7): the HTTP surface end to
//! end through a spawned hermetic `ticket serve` (`common::serve::Server`).
//! One binary, one module per area:
//!
//! - `api::docs` — TCK-k59a's project documents; `api::doc_edit` —
//!   TCK-pk5y's saves of them; `api::doc_create` — TCK-xrwq's new ones.
//! - `api::{tasks, assets, discussion, relations, sync, routing}` — TCK-0020's
//!   route matrix (CRUD + content + comments + questions + links +
//!   themes + list + search, the error mapping, strict bodies, project
//!   selection by path, the purge rule, sync GET purity and the
//!   exit-2→409 contract). Routing 404/405 envelopes live in `serve`
//!   next to the TCK-0019 lifecycle tests.
//! - `api::errors` — TCK-0pk8's route × error-status table, the router
//!   coverage guard (every route needs an error row and a named 200
//!   test), the 16 MiB body cap, asset caption/delete shapes.
//! - `sse::{contract, external, dedupe, resume, git}` — TCK-0021's feed;
//!   `sse::global` — TCK-st5d's cross-project one.
//! - `inbox` — TCK-st5d's cross-project `GET /api/questions`; `lookup` —
//!   TCK-9hkw's `GET /api/lookup`.
//! - `similarity` — TCK-1qaa's typed queries, index routes and background
//!   indexing.
//! - `parity` (API/CLI parity), `streams` (the streams API), `serve` (server
//!   lifecycle), `spa` (SPA asset serving), `guard` (TCK-s46e: the `Host`
//!   and `Origin` checks in front of every route), `unread` (TCK-s15v: a
//!   request body no one read, behind its answer).
//!
//! Filter by area: `cargo test --test server sse::dedupe::`.

#[path = "../common/mod.rs"]
mod common;

mod api;
mod guard;
mod inbox;
mod lookup;
mod parity;
mod serve;
mod similarity;
mod spa;
mod sse;
mod streams;
mod unread;
