# Spec — Embedding runner (optional feature)

Reference: SPEC §2.1 (fastembed-class, optional, downloadable), Q-021 (M4,
local, `similar` hidden unless enabled).

## Feature wiring

```toml
[features]
default = []
embeddings = ["dep:fastembed"]   # or ort+tokenizers; decide by CI build matrix
```

All embedding code lives in `src/embed/` behind `#[cfg(feature = "embeddings")]`;
`similar`/`index` commands compile to a helpful "built without the embeddings
feature — see docs" error otherwise (exit 1). CI adds a feature-build job.

## Model management

- Model pinned by name+revision in code (`MODELS.toml`-like const): default
  `all-MiniLM-L6-v2` ONNX quantized (or the fastembed default equivalent);
  decision recorded with rationale in `docs/adr/0002-embedding-model.md`
  (one-pager, part of this ticket).
- Cache `~/.cache/ticket/models/<name>-<rev>/`; download via `ureq`/`reqwest`
  (blocking, progress bar on TTY), sha256 verify against the pinned value;
  never silently fall back to another model.
- Cache-miss behaviors: `status` reports `model: missing`; `build` downloads;
  `similar` errors pointing at `ticket index build`.

## Chunking & index

- Chunk key: `(ticket_id, source, chunk_idx)` where source ∈ {title, desc,
  spec}; desc/spec split on markdown headings first, then blank-line
  paragraphs, hard cap 1500 chars (split mid-paragraph at sentence boundary
  when unavoidable); title always its own chunk.
- Chunk row: `{ticket, source, chunk_idx, text, text_hash, vec BLOB}` in
  `embeddings` table. Incremental: ticket whose `revision` is unchanged since
  last embed (store per-ticket `embedded_revision` in a side table) → skip;
  changed → delete+re-embed its chunks. Deleted tickets → chunks removed.
- Vector: f32 little-endian BLOB, dim from model (~384). No sqlite extension
  required — brute-force cosine at query time (10k chunks × 384 dims ≈ ms on
  laptop; revisit only with measured pain, note in code).

## Commands

```
ticket index status    # model (name/rev/present), chunks, stale tickets, dims
ticket index build     # incremental; --force = full rebuild
```

Both `--json`. `index` hidden from top-level help unless feature compiled in
(Q-021: `similar` hidden unless enabled — same for its plumbing).

## Tests

- Feature-off: build + full test suite green, `similar` error text.
- Feature-on: fixture end-to-end (embed → mutate one ticket → build → exactly
  that ticket's chunks replaced); delete cascade; stale accounting.
- Download: served-from-local-http test with wrong sha → refuse + clean error;
  cached path avoids network (assert no request).
- Determinism: same text → same vector (model is deterministic; guard against
  accidental nondeterministic providers).
