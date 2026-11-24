# ADR 0002: Embedding model

- **Status:** accepted (TCK-0029; TCK-0030 `ticket similar` builds on it);
  the 1.85-MSRV half of the fastembed pin rationale was retired by TCK-0046
  (2026-08-27) — see the amendment in §2; §3's lifecycle amended by ADR
  0006 (TCK-1qaa, 2026-11-24): `ticket serve` keeps the index fresh, and
  creates its tables, once the model is on disk
- **Date:** 2026-08-26
- **Ticket:** TCK-0029 — embedding runner (optional feature). Research:
  journal Run 1 (probe-verified evidence); corrections in Run 2.

## 1. Context

SPEC §2.1/Q-021 want optional, local, downloadable text embeddings behind
`ticket similar` (M4): no API keys, no runtime inference service, works
offline after the first fetch. The feature ships OFF by default
(`embeddings = ["dep:fastembed", "dep:ureq"]` in `crates/ticket/Cargo.toml`)
— default builds gain ZERO dependencies and the frozen help bytes are
unchanged (`index` is hidden without the feature).

## 2. Decision

**Model: `Xenova/all-MiniLM-L6-v2` (quantized ONNX) @ commit
`751bff37182d3f1213fa05d7196b954e230abad9`, apache-2.0.**

- 384-dim MiniLM-L6-v2 int8: ~23 MB total, ~1.3 ms/text measured on this
  machine, quality that is fine for "which ticket is this like" at
  personal-project scale.
- Xenova's `onnx/model_quantized.onnx` is the cross-platform int8 build;
  the official sentence-transformers repo ships per-arch int8 files (not
  portable — the research finding that settled the repo choice).
- Same license as upstream sentence-transformers (apache-2.0, verified
  via the HF API tags).
- Five pinned files (sha256 + commit-pinned URLs — never a moving
  `main`): the pins live in `crates/ticket/src/embed/model.rs`
  (`production_model()`). **Run-2 correction, on record:** the journal's
  pointer for `special_tokens_map.json` had a transposed hex pair
  (`…2b7779dd…`); the measured digest of the pinned file is
  `…2b7799dd…` (`b6d346be366a7d1d48332dbc9fdf3bf8960b5d879522b7799ddba59e76237ee3`)
  — the code pins the measured value, and the sha-verify path is what
  caught the typo.
- Self-managed download (ureq, rustls) to
  `~/.cache/ticket/models/<name>-<rev>/` (`TICKET_EMBED_MODELS_DIR`
  overrides); fastembed's own cache (`.fastembed_cache` in the CWD) is
  never used, and hf-hub is compiled out entirely — nothing but our
  fetcher can move model bytes.

**Inference: `fastembed =5.7.0`, user-defined-model API, batch size 1.**

- `=5.7.0` EXACT, `default-features = false` +
  `ort-download-binaries`: 5.8+ pins `ort` rc.11+ which declares
  rust-version 1.88 and hard-fails our `cargo +1.85` MSRV gate
  (probe-verified). 5.7.0 pins ort rc.10 (rust-version 1.81) — clean
  under 1.85. This freezes us behind upstream (6.0.1 as of 2026-08);
  lift when MSRV ≥ 1.88 and re-run the determinism probes.
- **Amendment (TCK-0046, 2026-08-27):** the 1.85 MSRV floor is retired —
  the workspace floor is now the dev stable (≥ 1.95), so the ort
  rust-version 1.88 blocker no longer applies and a fastembed bump is
  UNBLOCKED. The `=5.7.0` pin stays for now as the re-probed known-good;
  lifting it still requires re-running the Run-1 determinism probes
  (batch-1 padding behavior must be re-measured on the new version).
- `UserDefinedEmbeddingModel` + `Pooling::Mean` +
  `QuantizationMode::None` (the file is pre-quantized; fastembed's
  Dynamic mode is batch-dependent — wrong), `max_length = 256`.
- **Batch size 1, always**: fastembed 5.7.0 hardcodes
  `PaddingStrategy::BatchLongest`; the same text solo vs. batched
  differs in 384/384 floats (measured max 1.8e-2). One text per
  `embed()` call keeps the index a pure function of its input.
- Dims are measured from the model at load (384 production, 32 for the
  test fixture), stored per ticket — never hardcoded.
- Cross-machine bit-equality of vectors is NOT guaranteed (thread/SIMD);
  tests compare runs or use the deterministic fixture, never golden
  cross-platform vectors.

## 3. Storage & lifecycle consequences

- Tables `embeddings` (chunk rows, f32-LE BLOB) + `embeddings_state`
  (per-ticket `embedded_revision` + `model_sha` + dims) are created
  LAZILY at first `index build` — a logged deviation from the
  append-only-migration convention (a v3 migration would create the
  tables in every feature-off database; see `src/store/embeddings.rs`).
- A model pin bump changes `model_sha` → every stored vector is stale →
  the next build re-embeds everything (no silent model mixing).
- HF blocked/corrupt download → abort with the five-file manual
  placement list; nothing partial is persisted. Offline reruns use the
  cache with zero network (dead-URL test proves it).

## 4. Rejected alternatives (from the Run-1 evidence)

| Alternative | Why rejected |
|---|---|
| fastembed 5.17/6.x (ort rc.13) | pins ort rust-version 1.88 — dead at MSRV 1.85 |
| `ort` rc.10 + `tokenizers` by hand | ~100 LOC re-implementation of pooling/normalize (fallback B, kept in reserve) |
| candle | framework, no int8 MiniLM path |
| `reqwest` blocking for the fetch | drags a tokio runtime into the CLI |
| Official sentence-transformers ONNX | per-arch int8 files, not portable |
| API/embedding service | violates local/offline (SPEC §2.1) |

## 5. Test fixture

`tests/fixtures/embedding/tiny-random-BertModel/` (committed, ~0.5 MB):
random-weight BERT from `hf-internal-testing/tiny-random-BertModel` @
`fc08ad9cc33be9aef4f55cc80e16ef5ae3d5981c`, dim 32, bit-identical
repeats, runs through the IDENTICAL user-defined loader. No license tag
on that HF repo — HF-internal random-weight test artifact, near-zero
risk, on record here; the fallback is a one-off local export committed
as a checked-in artifact. The 23 MB production model is never committed.
