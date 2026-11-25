//! Ticket — a deliberately simple task tracker for personal, single-user
//! projects, optimized as the primary tracking interface for LLM coding
//! agents (see `docs/SPEC.md`).
//!
//! One binary, one embedded SQLite database per project, a git-friendly
//! markdown mirror, a markdown-native CLI with a `--json` escape hatch, and
//! a built-in agent↔human question loop.
//!
//! The TCK-0001 scaffold froze the CLI surface (see `cli`) with every
//! command but `version` stubbed; each module gained its real contents as
//! its ticket landed: `store` and `model` with TCK-0002, `project`
//! (init, registry, resolution) became live with TCK-0003, `task` (ticket
//! CRUD + lifecycle) with TCK-0004, `theme` (the theme registry) with
//! TCK-0008, and `server` (the `serve` axum skeleton) with TCK-0019.
//! `embed` (TCK-0029) exists only under the optional `embeddings` feature.

// AGENTS.md: no unwrap/expect on CLI paths — errors flow through
// TicketError. In-crate #[cfg(test)] code is exempt (clippy.toml); the
// integration-test crates under tests/ don't inherit this attribute.
#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod activity;
pub mod actor;
pub mod asset_log;
pub mod assets;
pub mod brief;
pub mod changes;
pub mod cli;
pub mod clock;
pub mod comments;
pub mod consts;
pub mod discussion;
pub mod doc_comment_log;
pub mod doc_comments;
pub mod doc_links;
pub(crate) mod doc_text;
pub mod docs;
#[cfg(feature = "embeddings")]
pub mod embed;
pub mod envelope;
pub mod error;
pub mod eventlog;
pub mod hashes;
pub mod ids;
pub mod lease;
pub mod lookup;
pub mod mirror;
pub mod model;
pub mod project;
pub mod query;
pub mod questions;
pub mod read_id;
pub mod render;
pub mod search;
pub mod server;
pub mod skeleton;
pub mod skill;
pub mod status_notes;
pub mod store;
pub mod streams;
pub mod sync;
pub mod task;
pub mod templates;
pub mod theme;
pub mod tty;

#[cfg(test)]
pub(crate) mod test_rng;
