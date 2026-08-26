//! The optional embedding infrastructure behind `ticket similar`
//! (TCK-0029, SPEC §2.1/Q-021). Compiled ONLY under
//! `--features embeddings`; default builds contain none of this code and
//! gain zero dependencies (see `Cargo.toml [features]`).
//!
//! - [`model`]: the commit-pinned model spec, the
//!   `~/.cache/ticket/models/<name>-<rev>/` cache, and the sha-verified
//!   self-managed download (`TICKET_EMBED_MODELS_DIR` overrides the
//!   root; hf-hub is compiled out of fastembed, so nothing else could
//!   ever fetch a model behind our back).
//! - [`chunk`]: title/desc/spec → chunk texts (headings, paragraphs,
//!   1500-char sentence-boundary cap).
//! - [`runner`]: the fastembed user-defined-model loader + the
//!   batch-size-1 embed rule.
//! - [`commands`]: `ticket index status` / `ticket index build
//!   [--force]` — the only writers of the embedding tables (never the
//!   ticket row, never the mirror — GATE-3 constraint).
//! - [`similar`]: `ticket similar <ID>` (TCK-0030) — the read-side
//!   query over the index: brute-force cosine over the stored chunk
//!   vectors, per-ticket max, top-k table (no re-embedding).
//!
//! The hidden-command plumbing (feature-off answer) lives in
//! `error::TicketError::embeddings_feature_missing` (compiled in every
//! configuration so the hidden `index`/`similar` commands can answer
//! without the feature).

pub mod chunk;
pub mod commands;
pub mod model;
pub mod runner;
pub mod similar;
