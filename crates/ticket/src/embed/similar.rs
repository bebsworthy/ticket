//! `ticket similar <ID>` (TCK-0030, SPEC §6/Q-021): rank every other
//! live ticket against the TARGET'S INDEXED chunk vectors — no
//! re-embedding at query time. Each candidate scores as the MAX cosine
//! over the cartesian of its chunks × the target's chunks (uniform
//! weights v1; a title boost stays a tunable constant for a day a
//! fixture ranking test demands it — decided by test, not speculation).
//!
//! ## Cosine (no schema change, no reindex)
//!
//! TCK-0029 stores f32-LE BLOBs with no norm column, and fastembed
//! L2-normalizes at embed time — but this module computes norms
//! DEFENSIVELY from the BLOBs at query time (`dot / (|a||b|)`, 384
//! mults — negligible next to the SQLite read) so correctness never
//! leans on the embedding-time property. An informational test pins
//! that stored vectors are unit-norm anyway.
//!
//! ## The score floor (TCK-0074)
//!
//! Candidates whose best chunk-pair cosine falls below
//! [`SIMILAR_SCORE_FLOOR`] are dropped BEFORE ranking: real single-domain
//! neighbors cluster ~0.4–0.6 and unrelated pairs sit well below 0.3, so
//! weak rows only crowd the top-k. `total` counts post-floor candidates;
//! the stale-drift accounting stays PRE-floor (the index's drift is
//! reportable regardless of what survives the floor). The floor is
//! server-side and lives in this one shared core, so the CLI and the API
//! twin (`similar_api_with` calls this function) honor it identically;
//! the scoreless FTS fallback never sees it.
//!
//! ## Live-filter knife-edge
//!
//! Chunks are removed only at BUILD time and deletes never trigger
//! builds (GATE-3: embeddings never ride ticket mutations), so a ticket
//! soft-deleted after the last build leaves stale chunk rows behind.
//! The candidate query joins live tickets (`deleted_at IS NULL` — see
//! [`crate::store::Store::live_embedding_chunks_excluding`]); a deleted
//! target answers with the shared NotFound envelope
//! ([`crate::task::require_live`]).
//!
//! ## Staleness (warning, never refusal)
//!
//! A ticket whose `revision` no longer equals its `embedded_revision`
//! moved since the last build. Results are still returned; the exact
//! line `⚠ index stale for N tickets — ticket index build` rides the
//! [`Output::warnings`](crate::envelope::Output) channel (stderr in
//! markdown mode, `data.warnings` in JSON, exit 2 / API 409 `ok:true` —
//! the house "committed but needs attention" shape). N counts the
//! stale tickets among the target + every scored candidate (before the
//! limit window: the index's drift, not the window's).
//!
//! All loops iterative (brute force is naturally iterative — the
//! TCK-0028 abort lesson); self-exclusion is structural (the candidate
//! query excludes the target's rows).

use std::collections::HashMap;
use std::path::Path;

use serde_json::json;

use crate::cli::CliContext;
use crate::embed::model::{model_present, models_root, production_model, ModelSpec};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::model::Ticket;
use crate::project::resolution::ResolvedProject;
use crate::render::{cell, inline_title};
use crate::store::{decode_vec, TicketFilter};
use crate::task;

/// Rows `ticket similar` prints per run (the `--limit` default; `0`
/// means unlimited, the `list --limit` convention).
pub const SIMILAR_DEFAULT_LIMIT: usize = 10;

/// The score floor (TCK-0074): candidates whose best chunk-pair cosine
/// is below this are dropped before ranking. Single-domain embedding
/// scores cluster ~0.4–0.6 for real neighbors and well below 0.3 for
/// unrelated pairs; the value is calibrated on the re-indexed TCK corpus
/// (real neighbors 0.50–0.58) and is ONE constant for CLI + API twin —
/// revisit per corpus if a panel over-filters.
pub const SIMILAR_SCORE_FLOOR: f32 = 0.35;

/// The same for a typed query. A phrase is shorter than a ticket's chunks
/// and scores lower against the ticket it describes.
pub const QUERY_SCORE_FLOOR: f32 = 0.3;

/// The score bar's width in block characters.
const BAR_WIDTH: usize = 10;

/// `ticket similar <ID> [--limit N]` (env wrapper): resolves the project
/// and the process models root, then dispatches to the injectable core.
pub fn cmd_similar(
    id: &str,
    limit: Option<usize>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let root = models_root()?;
    let limit = limit.unwrap_or(SIMILAR_DEFAULT_LIMIT);
    crate::read_id::read(id, ctx, |resolved, id| {
        similar_with(resolved, &production_model(), &root, id, limit)
    })
}

/// One ranked candidate row (the markdown cell and the JSON object are
/// both rendered from this).
#[derive(Debug, Clone)]
struct Candidate {
    id: String,
    score: f32,
    title: String,
    theme: Option<String>,
    release: Option<i64>,
    stale: bool,
}

/// The injectable `ticket similar` core — the SAME function the CLI
/// dispatch and the API twin handler call (parity by construction).
///
/// Error contract (all carrying the exact remedy `ticket index build`):
/// unknown or deleted id → the shared NotFound envelope; an empty index
/// or a missing model → Invalid; a target with no chunks because it was
/// never built → Invalid (same remedy class).
pub fn similar_with(
    resolved: &ResolvedProject,
    spec: &ModelSpec,
    root: &Path,
    id: &str,
    limit: usize,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    // NotFound (shared envelope) before anything index-shaped: an
    // unknown id is unknown regardless of the index state.
    let target = task::require_live(resolved, id)?;

    let counts = resolved.store.embedding_chunk_counts()?;
    if counts.total == 0 {
        return Err(index_empty_error());
    }
    if !model_present(spec, root) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "the embedding model is missing from {} — run `ticket index build` to \
                 fetch it (or point TICKET_EMBED_MODELS_DIR at the cache)",
                spec.cache_dir(root).display()
            ),
        ));
    }
    let target_rows = resolved.store.embedding_chunks_of(id)?;
    if target_rows.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "ticket {id} has no indexed chunks (never built, or rebuilt away) — run \
                 `ticket index build` first"
            ),
        ));
    }

    // Per-ticket bookkeeping: embedded_revision is the staleness lever.
    let state: HashMap<String, String> = resolved
        .store
        .embedding_state_rows()?
        .into_iter()
        .map(|row| (row.ticket, row.embedded_revision))
        .collect();
    let is_stale = |ticket_id: &str, revision: &str| {
        state.get(ticket_id).map(String::as_str) != Some(revision)
    };

    // Decode the target once, norms precomputed defensively (the
    // stored-unit-norm property is informational, never assumed).
    let target_vecs = target_rows
        .iter()
        .map(|row| decode(&row.vec))
        .collect::<Result<Vec<_>, _>>()?;

    // Live metadata for the candidate cells (the candidate chunk query
    // already joined live tickets — this map carries titles/themes).
    let live_rows = resolved.store.list_tickets(&TicketFilter::default())?;
    let live: HashMap<&str, &Ticket> = live_rows
        .iter()
        .map(|ticket| (ticket.id.as_str(), ticket))
        .collect();

    // Max cosine per ticket over the chunk cartesian.
    let candidate_rows = resolved.store.live_embedding_chunks_excluding(id)?;
    let mut scored: Vec<Candidate> = Vec::new();
    let mut stale_count = usize::from(is_stale(&target.id, &target.revision));
    for (ticket_id, score) in best_scores(
        candidate_rows
            .iter()
            .map(|row| (row.ticket.as_str(), row.vec.as_slice())),
        &target_vecs,
    )? {
        if let Some(ticket) = live.get(ticket_id.as_str()) {
            let stale = is_stale(&ticket_id, &ticket.revision);
            stale_count += usize::from(stale);
            scored.push(Candidate {
                id: ticket_id,
                score,
                title: ticket.title.clone(),
                theme: ticket.theme.clone(),
                release: ticket.release,
                stale,
            });
        }
    }

    // The floor drops weak candidates before ranking (TCK-0074);
    // `total` counts only post-floor candidates. Stale accounting above
    // stayed pre-floor on purpose: the index's drift is reportable
    // regardless of what survives the floor.
    scored.retain(|candidate| candidate.score >= SIMILAR_SCORE_FLOOR);

    // Rank: score descending, id ascending (deterministic on ties).
    scored.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    let total = scored.len();
    let window = if limit == 0 { total } else { limit };
    scored.truncate(window);
    let shown = scored.len();

    let data = json!({
        // TCK-0060: the engine tag the API's similar panel keys its row
        // rendering on (cosine score bar vs the FTS fallback's scoreless
        // snippets — the scales must never mix in one UI).
        "engine": "embeddings",
        "rows": scored
            .iter()
            .map(|candidate| {
                json!({
                    "id": candidate.id,
                    "score": candidate.score,
                    "title": candidate.title,
                    "theme": candidate.theme,
                    "release": candidate.release,
                    "stale": candidate.stale,
                    // The CLI's Shares cell (TCK-0060): theme/release
                    // equality markers as one string, so the panel never
                    // needs a per-row taskShow.
                    "shares": shares_cell(&target, candidate),
                })
            })
            .collect::<Vec<_>>(),
        "stale": stale_count,
        "shown": shown,
        "total": total,
    });

    let mut out = Output::new(similar_markdown(&target, &scored, total), data);
    if stale_count > 0 {
        out = out.with_warnings(vec![format!(
            "⚠ index stale for {stale_count} tickets — ticket index build"
        )]);
    }
    Ok(out)
}

/// The Invalid error for an empty index (no chunk rows at all — the
/// tables may not even exist yet).
fn index_empty_error() -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        "the embedding index is empty — run `ticket index build` to build it first",
    )
}

/// A vector and its norm (see the module docs for why norms are computed
/// at query time).
type Normed = (Vec<f32>, f32);

fn decode(blob: &[u8]) -> Result<Normed, TicketError> {
    let vector = decode_vec(blob)?;
    let norm = norm(&vector);
    Ok((vector, norm))
}

/// Each ticket's best cosine over `(ticket, vector bytes)` rows, which come
/// grouped by ticket, and `targets`. A pair of different dims (a pin bump
/// mid-crash) is undefined and skipped; a ticket with no scoreable pair is
/// left out.
fn best_scores<'a>(
    rows: impl Iterator<Item = (&'a str, &'a [u8])>,
    targets: &[Normed],
) -> Result<Vec<(String, f32)>, TicketError> {
    let mut best: Vec<(String, Option<f32>)> = Vec::new();
    for (ticket, blob) in rows {
        if best.last().is_none_or(|(last, _)| last != ticket) {
            best.push((ticket.to_string(), None));
        }
        let Some((_, current)) = best.last_mut() else {
            continue;
        };
        let (vector, vector_norm) = decode(blob)?;
        for (target, target_norm) in targets {
            if target.len() != vector.len() {
                continue;
            }
            let score = cosine(&vector, vector_norm, target, *target_norm);
            *current = Some(current.map_or(score, |held| held.max(score)));
        }
    }
    Ok(best
        .into_iter()
        .filter_map(|(ticket, score)| Some((ticket, score?)))
        .collect())
}

/// The tickets closest to a query's vector (TCK-1qaa), best first, ties by
/// id; what scores below [`QUERY_SCORE_FLOOR`] is dropped.
pub fn rank_query(
    rows: &[(String, Vec<u8>)],
    query: Vec<f32>,
) -> Result<Vec<(String, f32)>, TicketError> {
    let query_norm = norm(&query);
    let mut ranked = best_scores(
        rows.iter()
            .map(|(ticket, vec)| (ticket.as_str(), vec.as_slice())),
        &[(query, query_norm)],
    )?;
    ranked.retain(|(_, score)| *score >= QUERY_SCORE_FLOOR);
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Ok(ranked)
}

/// Cosine similarity with defensive norms: `dot / (|a||b|)`; a
/// zero-norm vector scores 0.0 (never NaN). Caller guarantees equal
/// lengths. Non-finite inputs (a corrupt f32 BLOB — NaN/Inf components,
/// the TCK-0030 F1 blob class, hardened by TCK-0031) get the same
/// treatment as zero-norm: score 0.0, never NaN — `total_cmp` ranks NaN
/// FIRST, so a single corrupt vector must never win the table.
fn cosine(a: &[f32], norm_a: f32, b: &[f32], norm_b: f32) -> f32 {
    if norm_a == 0.0 || norm_b == 0.0 || !norm_a.is_finite() || !norm_b.is_finite() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let score = dot / (norm_a * norm_b);
    if score.is_finite() {
        score
    } else {
        0.0
    }
}

/// Euclidean norm of a stored vector.
fn norm(vector: &[f32]) -> f32 {
    vector.iter().map(|value| value * value).sum::<f32>().sqrt()
}

/// The 10-character unicode score bar: `▓` per filled tenth, `░` for
/// the rest (negative scores clamp to an empty bar).
fn score_bar(score: f32) -> String {
    let filled = ((score * BAR_WIDTH as f32).round() as i64).clamp(0, BAR_WIDTH as i64) as usize;
    let mut bar = String::with_capacity(BAR_WIDTH * 4);
    for slot in 0..BAR_WIDTH {
        bar.push(if slot < filled { '▓' } else { '░' });
    }
    bar
}

/// The `Shares` cell: theme and/or release equality markers when
/// present (`theme: <slug>`, `release <n>`, both comma-joined; `-` when
/// the candidate shares neither).
fn shares_cell(target: &Ticket, candidate: &Candidate) -> String {
    let theme_shared = target.theme.is_some() && target.theme == candidate.theme;
    let release_shared = target.release.is_some() && target.release == candidate.release;
    match (theme_shared, release_shared) {
        (true, true) => format!(
            "theme: {}, release {}",
            candidate.theme.clone().unwrap_or_default(),
            candidate.release.unwrap_or_default()
        ),
        (true, false) => format!("theme: {}", candidate.theme.clone().unwrap_or_default()),
        (false, true) => format!("release {}", candidate.release.unwrap_or_default()),
        (false, false) => "-".to_string(),
    }
}

/// The markdown body: header `similar to <ID> (<title>) · top N of M`,
/// then the `# | Score | ID | Title | Shares` table (house `_None._`
/// when nothing scored). N is the shown window, M every scored
/// candidate.
fn similar_markdown(target: &Ticket, scored: &[Candidate], total: usize) -> String {
    let mut out = format!(
        "similar to {} ({}) · top {} of {}",
        target.id,
        inline_title(&target.title),
        scored.len(),
        total
    );
    if scored.is_empty() {
        out.push_str("\n\n_None._");
        return out;
    }
    out.push_str("\n\n| # | Score | ID | Title | Shares |");
    out.push_str("\n|---|---|---|---|---|");
    for (place, candidate) in scored.iter().enumerate() {
        out.push_str(&format!(
            "\n| {} | {} {:.2} | {} | {} | {} |",
            place + 1,
            score_bar(candidate.score),
            candidate.score,
            candidate.id,
            cell(&inline_title(&candidate.title)),
            cell(&shares_cell(target, candidate)),
        ));
    }
    out
}

// Pure-half unit tests (the pipeline lives in tests/cli/similar.rs against
// seeded vectors — the honest-ranking rule: never assert semantics
// through the random-weight fixture model).
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_bar_shapes_and_clamps() {
        assert_eq!(score_bar(0.81), "▓▓▓▓▓▓▓▓░░");
        assert_eq!(score_bar(0.52), "▓▓▓▓▓░░░░░");
        assert_eq!(score_bar(1.0), "▓▓▓▓▓▓▓▓▓▓");
        assert_eq!(score_bar(0.0), "░░░░░░░░░░");
        assert_eq!(score_bar(-1.0), "░░░░░░░░░░");
        assert_eq!(score_bar(2.0), "▓▓▓▓▓▓▓▓▓▓");
        // Round-to-nearest tenth, not truncate.
        assert_eq!(score_bar(0.55), "▓▓▓▓▓▓░░░░");
    }

    #[test]
    fn cosine_matches_hand_values() {
        let unit = |v: [f32; 3]| (v.to_vec(), norm(&v));
        let (a, a_norm) = unit([0.6f32, 0.8, 0.0]);
        let (b, b_norm) = unit([1.0f32, 0.0, 0.0]);
        let (c, c_norm) = unit([0.0f32, 0.0, 1.0]);
        let (z, z_norm) = unit([0.0f32, 0.0, 0.0]);
        assert!((cosine(&a, a_norm, &b, b_norm) - 0.6).abs() < 1e-6);
        assert!(
            (cosine(&a, a_norm, &a, a_norm) - 1.0).abs() < 1e-6,
            "unit vector self-similarity"
        );
        assert!((cosine(&a, a_norm, &c, c_norm) - 0.0).abs() < 1e-6);
        // Zero vector: 0.0, never NaN.
        assert_eq!(cosine(&z, z_norm, &a, a_norm), 0.0);
        // Non-finite vectors (TCK-0031 hardening): same 0.0 treatment —
        // total_cmp ranks NaN first, so this is what keeps corrupt blobs
        // from winning the table.
        let (n, n_norm) = unit([f32::NAN, 1.0, 0.0]);
        assert!(n_norm.is_nan());
        assert_eq!(cosine(&n, n_norm, &a, a_norm), 0.0);
        let (i, i_norm) = unit([f32::INFINITY, 0.0, 1.0]);
        assert!(i_norm.is_infinite());
        assert_eq!(cosine(&i, i_norm, &a, a_norm), 0.0);
    }

    #[test]
    fn shares_cell_combinations() {
        let target = Ticket {
            id: "T-0001".to_string(),
            was: None,
            num: 1,
            title: "Target".to_string(),
            status: "todo".to_string(),
            theme: Some("mirror-sync".to_string()),
            release: Some(1),
            card_rank: None,
            created_at: String::new(),
            modified_at: String::new(),
            closed_at: None,
            status_changed_at: String::new(),
            status_history: Vec::new(),
            desc_hash: String::new(),
            spec_hash: String::new(),
            report_hash: String::new(),
            revision: String::new(),
            assignee: None,
            claimed_at: None,
            lease: None,
            description: String::new(),
            spec: String::new(),
            report: String::new(),
            deleted_at: None,
        };
        let both = Candidate {
            id: "T-0002".to_string(),
            score: 0.9,
            title: "Both".to_string(),
            theme: Some("mirror-sync".to_string()),
            release: Some(1),
            stale: false,
        };
        assert_eq!(shares_cell(&target, &both), "theme: mirror-sync, release 1");
        let theme_only = Candidate {
            theme: Some("mirror-sync".to_string()),
            release: Some(2),
            ..both.clone()
        };
        assert_eq!(shares_cell(&target, &theme_only), "theme: mirror-sync");
        let release_only = Candidate {
            theme: Some("other".to_string()),
            release: Some(1),
            ..both.clone()
        };
        assert_eq!(shares_cell(&target, &release_only), "release 1");
        let neither = Candidate {
            theme: None,
            release: None,
            ..both.clone()
        };
        assert_eq!(shares_cell(&target, &neither), "-");
        // A target without a theme/release shares nothing.
        let bare_target = crate::model::Ticket {
            theme: None,
            release: None,
            ..target
        };
        assert_eq!(shares_cell(&bare_target, &both), "-");
    }
}
