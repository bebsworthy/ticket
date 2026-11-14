# De-boilerplate the embedding index; floor weak similar scores

## Goal

`ticket similar` / the detail panel saturate at cosine 1.0 because the chunker
emits template headings (`## Goal`, `## Tests`, ...) as standalone chunks shared
verbatim across dozens of tickets; identical text -> identical vectors -> every
template-sharer ties at the ceiling and the id-ascending tie-break picks the
cohort by ticket number. Fix the chunker, make existing indexes heal
themselves, and stop showing weak rows.

## Ground truth (measured 2026-08-29, dogfood TCK index, read-only)

- bare-heading chunks: `## Acceptance` x32 tickets, `## Scope` x31, `## Tests`
  x23, `## Goal` x16, `## Acceptance criteria` x11, `## Fix` x7, `## Design` x6
- title chunks are healthy: distinct vectors, sane cosines (0.13-0.26)
- clean ticket (no template headings) TCK-sc5p returns right neighbors at
  0.50-0.58 -> the model is fine, the chunker is the bug

## Design

- D1 chunker (chunk.rs): when a section starts with an ATX heading and has
  body paragraphs, the first chunk = heading + blank line + FIRST body
  paragraph; remaining body paragraphs stay their own chunks. A section that
  is only a heading produces NO chunk. Sections without a leading heading,
  sentence/oversize splitting, and determinism (rebuild == incremental) keep
  current behavior; a glued chunk over CHUNK_MAX_CHARS goes through
  split_oversized with the heading riding the first piece.
- D2 pipeline identity (chunk.rs + embed commands/store): new
  CHUNK_RULES_VERSION const in chunk.rs (bump on any chunking-rule change);
  embeddings staleness compares a pipeline identity = model identity + chunk
  rules version (sha256 of identity hex + version — exact composition is the
  implementer's, must be stable + unit-tested). Stored in the existing
  embeddings_state.model_sha column (column doc comment updated to "pipeline
  identity") — NO schema migration, append-only rule intact. Effect: after
  upgrading, a plain `ticket index build` re-embeds everything once, then
  incremental resumes as before.
- D3 score floor (embed/similar.rs, ONE constant applied at the shared
  embeddings scoring point — CLI + HTTP twin must both honor it):
  SIMILAR_SCORE_FLOOR = 0.35 f32; candidates whose best score < floor are
  dropped before ranking; `total` counts only post-floor candidates (FTS
  fallback is scoreless and unaffected). DECIDED (q-000006 approved by the
  user in session, 2026-08-29): ship the floor with the chunker fix; 0.35 is
  the initial value, sanity-checked against the re-indexed TCK corpus before
  commit (real neighbors sit 0.50-0.58, unrelated pairs well below 0.3).
  DECIDED: the floor applies to CLI similar too — agents get the same noise
  removal.
- D4 scope guard: no new commands/flags (q-000007 DECIDED: no rebuild-all —
  landing note tells users to run `ticket index build` per project); CLI
  tree/help bytes unchanged; SKILL.md fence unchanged. SPA expected untouched
  (floor is server-side; the panel's empty state already covers "nothing
  above the floor").

## Contract surfaces that move in the same diff

- chunk rules are spec-exact (TCK-zg3w): update the chunking-rules text in
  docs/SPEC.md, add the floor sentence to §7, note the pipeline identity
  where embeddings staleness is described; SPEC changelog 0.4.4.
- golden changes (similar markdown, fixture-pinned chunk counts) MUST ride
  with an MD_FMT_VERSION changed line — additive-marker paragraph, value
  stays 1 (scripts/check-goldens.sh enforces).
- CHANGELOG product entry (includes the upgrade note: run `ticket index
  build` per project after upgrading).

## Test plan

- chunk.rs unit tests: heading+first-para glued; heading-only section drops;
  no-leading-heading section unchanged; oversize glue splits with the
  heading in the first piece; determinism.
- pipeline identity: differs from the bare model identity, stable, tracks
  CHUNK_RULES_VERSION; an index-build integration test asserts
  embeddings_state stores the pipeline identity and that a stale-scheme row
  (simulated by rewriting the stored sha) re-embeds on the next build while
  a current-scheme row does not.
- floor: fake-embedder core test with vectors above/below the floor — rows
  dropped, total reflects the floor, limit composes.
- goldens re-recorded; cargo test (both legs), clippy, fmt, just check green.

## Risks

- floor calibrated on TCK only; BRL's corpus may sit differently — one
  constant, revisit if BRL's panel over-filters (noted in CHANGELOG).
- fenced-marker-only chunks (` ``` `, 5 rows) remain — out of scope.
