//! The `api` test binary (TCK-96sw): the HTTP route matrix and the SSE
//! change feed end to end through a spawned hermetic `ticket serve`
//! (`common::serve::Server`). One binary, one module per area:
//!
//! - `tasks`, `discussion`, `relations`, `sync`, `routing` — TCK-0020's
//!   route matrix (CRUD + content + comments + questions + links +
//!   themes + list + search, the error mapping, strict bodies, project
//!   selection by path, the purge rule, sync GET purity and the
//!   exit-2→409 contract). Routing 404/405 envelopes live in
//!   `tests/serve.rs` next to the TCK-0019 lifecycle tests.
//! - `errors` — TCK-0pk8's route × error-status table, the router
//!   coverage guard (every route needs an error row and a named 200
//!   test), the 16 MiB body cap, asset caption/delete shapes.
//! - `sse::{contract, external, dedupe, resume, git}` — TCK-0021's feed.
//!
//! Filter by area: `cargo test --test api sse::dedupe::`. TCK-q9f7 adds
//! the remaining server suites here as further modules.

#[path = "../common/mod.rs"]
mod common;

mod discussion;
mod errors;
mod relations;
mod routing;
mod sse;
mod sync;
mod tasks;
