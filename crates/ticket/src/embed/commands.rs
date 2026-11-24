//! `ticket index …` (TCK-0029, SPEC §2.1): `status` (model presence,
//! chunk counts, staleness, dims) and `build [--force]` (incremental
//! index build). Both shapes render markdown by default and the JSON
//! envelope under `--json`, like every other command.
//!
//! GATE-3 constraint: `index build` writes ONLY the `embeddings` /
//! `embeddings_state` tables. It never touches `tickets` (no
//! `modified_at`/`revision` churn), `mirror_state`, the mirror files, or
//! the SSE feed — the index is a pure derived cache. Commands report its
//! staleness and never refresh it; `ticket serve` does, in the background
//! and under the same constraint (ADR 0006, `server::similarity`).
//!
//! Incremental rule (spec): a live ticket is re-embedded when
//! - it has no `embeddings_state` row (new), or
//! - its stored `embedded_revision` differs from the ticket's current
//!   `revision` (mutated), or
//! - the stored `model_sha` differs from the pipeline identity —
//!   sha256 over the pinned ONNX sha and the chunk-rules version
//!   (`ModelSpec::pipeline_identity`) — so a model pin bump OR a
//!   chunking-rule change (TCK-0074) marks every vector stale, or
//! - `--force` was passed.
//!
//! Unchanged tickets are skipped; a re-embedded ticket's chunks are
//! deleted and re-inserted atomically; tickets that stopped being live
//! (soft delete) have their chunks removed. A hard purge cascades the
//! rows away via the schema's FK.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use serde_json::{json, Value};

use crate::cli::{CliContext, IndexCommand};
use crate::embed::chunk::chunks_for_ticket;
use crate::embed::model::{ensure_model, model_present, models_root, production_model, ModelSpec};
use crate::embed::runner::Embedder;
use crate::envelope::Output;
use crate::error::TicketError;
use crate::hashes::file_hash;
use crate::model::Ticket;
use crate::project::resolution::{resolve, ResolvedProject};
use crate::store::{encode_vec, NewEmbeddingChunk, TicketFilter};
use crate::tty;

/// `ticket index <command>` (env wrapper): resolves the project and the
/// process models root, then dispatches to the injectable core.
pub fn cmd_index(command: &IndexCommand, ctx: &CliContext) -> Result<Output, TicketError> {
    let spec = production_model();
    let root = models_root()?;
    match command {
        IndexCommand::Status => index_status_with(&resolve(ctx)?, &spec, &root),
        IndexCommand::Build { force } => {
            index_build_with(&resolve(ctx)?, &spec, &root, *force, tty::stderr_is_tty())
        }
    }
}

/// One chunk ready for storage (owned twin of [`NewEmbeddingChunk`] —
/// the borrow-based store input is built at the write boundary).
pub(crate) struct StoredChunk {
    source: &'static str,
    chunk_idx: i64,
    text: String,
    text_hash: String,
    vec: Vec<u8>,
}

impl StoredChunk {
    pub(crate) fn row(&self) -> NewEmbeddingChunk<'_> {
        NewEmbeddingChunk {
            source: self.source,
            chunk_idx: self.chunk_idx,
            text: &self.text,
            text_hash: &self.text_hash,
            vec: &self.vec,
        }
    }
}

/// A ticket's chunks, each with the vector `vector` gives its text.
pub(crate) fn embed_ticket(
    ticket: &Ticket,
    mut vector: impl FnMut(&str) -> Result<Vec<u8>, TicketError>,
) -> Result<Vec<StoredChunk>, TicketError> {
    chunks_for_ticket(ticket)
        .into_iter()
        .map(|chunk| {
            Ok(StoredChunk {
                source: chunk.source,
                chunk_idx: chunk.chunk_idx as i64,
                text_hash: file_hash(chunk.text.as_bytes()),
                vec: vector(&chunk.text)?,
                text: chunk.text,
            })
        })
        .collect()
}

/// The staleness computation shared by both commands: for the live
/// tickets, which ones are up-to-date under the current pipeline
/// identity (model + chunk rules). Returns
/// `(live_count, up_to_date_ids, stale_ids)`.
fn staleness(
    resolved: &ResolvedProject,
    pipeline_identity: &str,
) -> Result<(usize, Vec<String>, Vec<String>), TicketError> {
    let live = resolved.store.list_tickets(&TicketFilter::default())?;
    let state: HashMap<String, (String, String)> = resolved
        .store
        .embedding_state_rows()?
        .into_iter()
        .map(|row| (row.ticket, (row.embedded_revision, row.model_sha)))
        .collect();
    let mut up_to_date = Vec::new();
    let mut stale = Vec::new();
    for ticket in &live {
        match state.get(&ticket.id) {
            Some((embedded_revision, model_sha))
                if *embedded_revision == ticket.revision && model_sha == pipeline_identity =>
            {
                up_to_date.push(ticket.id.clone());
            }
            _ => stale.push(ticket.id.clone()),
        }
    }
    Ok((live.len(), up_to_date, stale))
}

/// The `model` block both outputs share (name/revision/license/sha/path/
/// presence).
fn model_json(spec: &ModelSpec, root: &Path, present: bool) -> Value {
    json!({
        "name": spec.name,
        "revision": spec.revision,
        "license": spec.license,
        "sha256": spec.identity_sha(),
        "path": spec.cache_dir(root),
        "present": present,
    })
}

/// The injectable `ticket index status` core.
pub fn index_status_with(
    resolved: &ResolvedProject,
    spec: &ModelSpec,
    root: &Path,
) -> Result<Output, TicketError> {
    let present = model_present(spec, root);
    let counts = resolved.store.embedding_chunk_counts()?;
    let (live, up_to_date, stale) = staleness(resolved, &spec.pipeline_identity())?;
    let orphans = resolved.store.orphaned_embedding_tickets()?;
    let dims = resolved
        .store
        .embedding_state_rows()?
        .iter()
        .map(|row| row.dims)
        .max();

    let model_line = if present {
        format!(
            "model: {} @ {} ({}) — present",
            spec.name,
            &spec.revision[..12.min(spec.revision.len())],
            spec.license
        )
    } else {
        format!(
            "model: {} @ {} ({}) — MISSING (run `ticket index build` to fetch)",
            spec.name,
            &spec.revision[..12.min(spec.revision.len())],
            spec.license
        )
    };
    let dims_line = match dims {
        Some(dims) => format!("dims: {dims}"),
        None => "dims: - (nothing embedded yet)".to_string(),
    };
    let markdown = format!(
        "{model_line}\n\
         chunks: {total} (title {title} · desc {desc} · spec {spec})\n\
         tickets: {live} live · {embedded} embedded · {stale} stale · {orphan} orphaned\n\
         {dims_line}",
        total = counts.total,
        title = counts.title,
        desc = counts.desc,
        spec = counts.spec,
        embedded = up_to_date.len(),
        stale = stale.len(),
        orphan = orphans.len(),
    );
    let data = json!({
        "model": model_json(spec, root, present),
        "chunks": {
            "total": counts.total,
            "title": counts.title,
            "desc": counts.desc,
            "spec": counts.spec,
        },
        "tickets": {
            "live": live,
            "embedded": up_to_date.len(),
            "stale": stale.len(),
            "stale_ids": stale,
            "orphaned": orphans.len(),
        },
        "dims": dims,
    });
    Ok(Output::new(markdown, data))
}

/// The injectable `ticket index build` core. `tty` gates progress output
/// (stderr); everything else is silent for agent pipelines.
pub fn index_build_with(
    resolved: &ResolvedProject,
    spec: &ModelSpec,
    root: &Path,
    force: bool,
    tty: bool,
) -> Result<Output, TicketError> {
    let started = Instant::now();
    let was_present = model_present(spec, root);
    // Downloads (first run, or a cache-miss re-fetch) with pinned-sha
    // verification; a mismatch aborts BEFORE anything is written to the
    // database.
    let model_dir = ensure_model(spec, root, tty)?;
    // The model sha stays what the build output names (the download's
    // provenance); the PIPELINE identity is what staleness compares and
    // what gets stored per ticket (TCK-0074).
    let identity = spec.identity_sha().to_string();
    let pipeline = spec.pipeline_identity();
    let mut embedder = Embedder::load(&model_dir, &spec.onnx_path)?;
    let dims = embedder.dims;
    resolved.store.ensure_embeddings_tables()?;

    // Orphans first (chunks of tickets that stopped being live), then
    // the stale set, then the re-embeds.
    let mut removed = 0usize;
    for ticket in resolved.store.orphaned_embedding_tickets()? {
        removed += resolved.store.remove_ticket_embeddings(&ticket)?;
    }
    let live = resolved.store.list_tickets(&TicketFilter::default())?;
    let state: HashMap<String, (String, String)> = resolved
        .store
        .embedding_state_rows()?
        .into_iter()
        .map(|row| (row.ticket, (row.embedded_revision, row.model_sha)))
        .collect();
    let stale: Vec<_> = live
        .iter()
        .filter(|ticket| {
            force
                || !state.contains_key(&ticket.id)
                || state
                    .get(&ticket.id)
                    .is_some_and(|(embedded_revision, model_sha)| {
                        *embedded_revision != ticket.revision || *model_sha != pipeline
                    })
        })
        .collect();
    let skipped = live.len() - stale.len();

    let mut embedded_chunks = 0usize;
    let total = stale.len();
    for (done, ticket) in stale.iter().enumerate() {
        if tty {
            // Progress to stderr only on a TTY (and write-failure-tolerant,
            // like every CLI emission here — a closed pipe must not panic).
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "  embedding {} ({}/{})", ticket.id, done + 1, total);
            let _ = stderr.flush();
        }
        // ONE text per embed call — the determinism rule (see
        // `embed::runner`).
        let stored = embed_ticket(ticket, |text| Ok(encode_vec(&embedder.embed(text)?)))?;
        embedded_chunks += stored.len();
        let rows: Vec<NewEmbeddingChunk<'_>> = stored.iter().map(StoredChunk::row).collect();
        resolved.store.replace_ticket_embeddings(
            &ticket.id,
            &ticket.revision,
            &pipeline,
            dims,
            &rows,
        )?;
    }
    let elapsed_ms = started.elapsed().as_millis();
    let markdown = format!(
        "model: {} @ {} ({}, sha256 {})\n\
         embedded {tickets} tickets · {chunks} chunks (dims {dims}) · {skipped} up-to-date · \
         {removed} removed{forced} · {secs:.1}s",
        spec.name,
        &spec.revision[..12.min(spec.revision.len())],
        spec.license,
        identity,
        tickets = stale.len(),
        chunks = embedded_chunks,
        skipped = skipped,
        forced = if force { " (forced)" } else { "" },
        secs = started.elapsed().as_secs_f32(),
    );
    let data = json!({
        "model": model_json(spec, root, true),
        "build": {
            "tickets": stale.len(),
            "chunks": embedded_chunks,
            "up_to_date": skipped,
            "removed": removed,
            "dims": dims,
            "force": force,
            "downloaded": !was_present,
            "elapsed_ms": elapsed_ms,
        },
    });
    Ok(Output::new(markdown, data))
}
