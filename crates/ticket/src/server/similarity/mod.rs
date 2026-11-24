//! Similarity in the server (TCK-1qaa, ADR 0006): what a typed query and the
//! similar panel are answered with, the one action that fetches the model
//! and builds a project's index, and the background work that keeps the
//! indexes fresh.
//!
//! With the `embeddings` feature this is [`engine`]. Without it the same
//! type answers every query with ranked word matches and says why
//! ([`Reason`]). The handlers are in [`super::api`].

#[cfg(feature = "embeddings")]
mod engine;
#[cfg(not(feature = "embeddings"))]
mod none;

#[cfg(feature = "embeddings")]
pub(super) use engine::Engine;
#[cfg(not(feature = "embeddings"))]
pub(super) use none::Engine;

use serde_json::Value;

use crate::error::TicketError;
use crate::project::resolution::ResolvedProject;
use crate::search::{similar_words_with, SIMILAR_WORDS_DEFAULT_LIMIT};

use super::api::{run_core, SharedProject};

/// Opts `ticket serve` out of the background indexing (`off`). The model is
/// then still used, and the button still builds.
#[cfg(feature = "embeddings")]
const AUTO_INDEX_ENV: &str = "TICKET_AUTO_INDEX";

/// The longest query looked at, in bytes: the model reads 256 tokens.
const QUERY_MAX: usize = 4000;

/// Why an answer is word matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // each build gives its own of these
enum Reason {
    /// This build has no engine.
    NotCompiled,
    ModelMissing,
    /// The project has no usable index rows.
    IndexMissing,
    /// The ticket asked about has none.
    TicketNotIndexed,
    /// The model does not load or run.
    EngineFailed,
    /// Too many queries at once.
    Busy,
}

impl Reason {
    fn as_str(self) -> &'static str {
        match self {
            Reason::NotCompiled => "not_compiled",
            Reason::ModelMissing => "model_missing",
            Reason::IndexMissing => "index_missing",
            Reason::TicketNotIndexed => "ticket_not_indexed",
            Reason::EngineFailed => "engine_failed",
            Reason::Busy => "busy",
        }
    }
}

/// The query text that is looked at: trimmed and cut to [`QUERY_MAX`].
fn clip(text: &str) -> &str {
    let text = text.trim();
    let mut end = text.len().min(QUERY_MAX);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The word-match answer.
async fn words(
    project: SharedProject,
    text: String,
    reason: Reason,
    limit: Option<usize>,
) -> Result<Value, TicketError> {
    run_core(project, move |resolved: &mut ResolvedProject| {
        similar_words_with(
            resolved,
            &text,
            reason.as_str(),
            limit.unwrap_or(SIMILAR_WORDS_DEFAULT_LIMIT),
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_query_is_cut_on_a_character() {
        assert_eq!(clip("  two words "), "two words");
        let cut = clip(&"é".repeat(QUERY_MAX)).len();
        assert_eq!(cut, QUERY_MAX);
        assert_eq!(
            clip(&format!("a{}", "é".repeat(QUERY_MAX))).len(),
            QUERY_MAX - 1
        );
    }
}
