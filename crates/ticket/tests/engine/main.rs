//! The `engine` test binary (TCK-q9f7): the in-process library suites
//! (no binary spawn), grouped by area:
//!
//! - `store::` — the SQLite store per entity (`open`, `tickets`, `claim`,
//!   `comments`, `content`, `links`, `questions`, `themes`, `fts`,
//!   `status_changed`, `ids`, `hashes`);
//! - `commands::` — the command layer (`*_commands`, plus `order`, the
//!   board-order suite);
//! - `mirror::` — the markdown mirror (`core`, `eof`, `layout`, `import`,
//!   `status_history`, `board_rank`);
//! - `sync::` — `core`, `resolve`, `discussion`, `shared_state`,
//!   `history_log`, `seed_history`;
//! - `project::` — `core`, `worktree`;
//! - top level: `parents`, `search`, `assets`, `reanchor`, `skill`,
//!   `status_notes`, `templates`, `activity`, `query`, `changes`, `docs`, `doc_edit`, `doc_create`, `doc_links`, and `fuzz` (the stable twin of the cargo-fuzz targets).
//!
//! Filter by area: `cargo test --test engine sync::core::`.

#[path = "../common/mod.rs"]
mod common;

mod activity;
mod assets;
mod changes;
mod commands;
mod doc_comments;
mod doc_create;
mod doc_edit;
mod doc_links;
mod docs;
mod fuzz;
mod mirror;
mod parents;
mod project;
mod query;
mod reanchor;
mod search;
mod skill;
mod status_notes;
mod store;
mod sync;
mod templates;
