//! The inference runner (TCK-0029): fastembed's **user-defined-model**
//! API over locally cached files — zero network (hf-hub is compiled out;
//! the model bytes come from our own cache directory, see `embed::model`).
//!
//! Construction pins (journal Run 1, probe-verified end-to-end):
//! `UserDefinedEmbeddingModel::new(onnx, TokenizerFiles{…})` with
//! [`Pooling::Mean`] and [`QuantizationMode::None`] — the pinned file is
//! ALREADY int8-quantized, and fastembed's `Dynamic` mode is
//! batch-dependent (wrong); `InitOptionsUserDefined` with
//! `max_length = 256` (MiniLM's context; longer chunks are token-truncated
//! by the tokenizer, which the 1500-char chunk cap makes rare).
//!
//! ## THE BATCH-SIZE-1 RULE (determinism contract)
//!
//! fastembed 5.7.0 hardcodes `PaddingStrategy::BatchLongest`: the same
//! text embedded solo vs. in a batch differs in 384/384 floats (measured
//! max 1.8e-2, journal Run 1). [`Embedder::embed`] therefore embeds
//! EXACTLY ONE text per call and passes `Some(1)` — a cached index must
//! be a pure function of its input text. Cross-machine bit-equality is
//! still NOT guaranteed (thread/SIMD scheduling); tests pin per-platform
//! or compare against a second run, never against hardcoded vectors.
//!
//! Dims are MEASURED from the model at load (a probe embed), never
//! hardcoded: 384 for the production MiniLM, 32 for the test fixture.

use std::path::Path;

use fastembed::{
    InitOptionsUserDefined, Pooling, QuantizationMode, TextEmbedding, TokenizerFiles,
    UserDefinedEmbeddingModel,
};

use crate::error::{ErrorKind, TicketError};

/// The token budget passed to the tokenizer (MiniLM's 256-token context).
const MAX_LENGTH: usize = 256;

/// A loaded embedding model. `embed` needs `&mut` (fastembed's inference
/// mutates session state); one per process per build run.
pub struct Embedder {
    model: TextEmbedding,
    /// Output dimensionality, measured at load (see the module docs).
    pub dims: usize,
}

impl Embedder {
    /// Load the model from a verified cache directory: `onnx_path` is the
    /// repo-relative ONNX path (`onnx/model_quantized.onnx` in
    /// production, `onnx/model.onnx` for the test fixture); the four
    /// tokenizer files are read from their pinned sibling paths. File
    /// read errors carry the offending path; fastembed errors are storage
    /// errors with the upstream message.
    pub fn load(dir: &Path, onnx_path: &str) -> Result<Embedder, TicketError> {
        let read = |relative: &str| -> Result<Vec<u8>, TicketError> {
            let path = dir.join(relative);
            std::fs::read(&path).map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!(
                        "cannot read model file {}: {err} — run `ticket index build` to \
                         (re)fetch the model",
                        path.display()
                    ),
                )
            })
        };
        let user_defined = UserDefinedEmbeddingModel::new(
            read(onnx_path)?,
            TokenizerFiles {
                tokenizer_file: read("tokenizer.json")?,
                config_file: read("config.json")?,
                special_tokens_map_file: read("special_tokens_map.json")?,
                tokenizer_config_file: read("tokenizer_config.json")?,
            },
        )
        .with_pooling(Pooling::Mean)
        .with_quantization(QuantizationMode::None);
        let options = InitOptionsUserDefined::new().with_max_length(MAX_LENGTH);
        let mut model =
            TextEmbedding::try_new_from_user_defined(user_defined, options).map_err(|err| {
                TicketError::new(
                    ErrorKind::Storage,
                    format!(
                        "cannot initialize the embedding model in {}: {err}",
                        dir.display()
                    ),
                )
            })?;
        // Measure the dimensionality instead of assuming it (the fixture
        // is 32-dim, production 384).
        let dims = model
            .embed(vec![String::new()], Some(1))
            .map_err(|err| {
                TicketError::new(ErrorKind::Storage, format!("embedding model error: {err}"))
            })?
            .first()
            .map(Vec::len)
            .unwrap_or(0);
        if dims == 0 {
            return Err(TicketError::new(
                ErrorKind::Storage,
                "embedding model returned an empty vector — the ONNX file is unusable",
            ));
        }
        Ok(Embedder { model, dims })
    }

    /// Embed ONE text (the batch-size-1 rule — see the module docs).
    /// Returns the raw f32 vector, normalized by fastembed's mean-pooling
    /// post-processing.
    pub fn embed(&mut self, text: &str) -> Result<Vec<f32>, TicketError> {
        let mut batch = self
            .model
            .embed(vec![text.to_string()], Some(1))
            .map_err(|err| {
                TicketError::new(ErrorKind::Storage, format!("embedding model error: {err}"))
            })?;
        if batch.len() != 1 {
            return Err(TicketError::new(
                ErrorKind::Storage,
                format!(
                    "embedding model returned {} vectors for one input (batch-size-1 \
                     invariant violated)",
                    batch.len()
                ),
            ));
        }
        Ok(batch.remove(0))
    }
}
