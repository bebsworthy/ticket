//! The `cli` test binary (TCK-q9f7): every suite that drives the real
//! `ticket` binary (spawned through `common::World` / `common::cli`), one
//! module per command or flow. `*_cli.rs` suites became `<command>`
//! (`similar_cli` → `similar_stub`); `cli_exec` → `exec`, `cli_errors` →
//! `errors`.
//!
//! Filter by module: `cargo test --test cli sync::`.

#[path = "../common/mod.rs"]
mod common;

mod asset_merge;
mod assets;
mod changes;
mod checkout;
mod claim;
mod comments;
mod content;
mod doc_comments;
mod duplicate_ids;
mod e2e_loop;
#[cfg(feature = "embeddings")]
mod embed;
mod errors;
mod exec;
mod fresh_db;
mod idempotent_create;
mod import;
#[cfg(not(feature = "embeddings"))]
mod index;
mod init_gitignore;
mod links;
mod list;
mod merge_driver;
mod mirror;
mod no_spec;
mod open_blockers;
mod partial_ids;
mod project;
mod query;
mod questions;
mod reanchor;
mod report;
mod resolve;
mod search;
#[cfg(feature = "embeddings")]
mod similar;
#[cfg(not(feature = "embeddings"))]
mod similar_stub;
mod skill;
mod streams;
mod sync;
mod task;
mod templates;
mod theme;
mod worktree;
