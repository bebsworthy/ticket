# Spec — Anchor re-anchoring engine

Reference: SPEC §4.2 (anchoring semantics), TCK-0005 (doc hashes), Q-006 decision.

## Algorithm (pure, no I/O — unit-testable)

Inputs: old doc, new doc, comments anchored to that doc (each: old from/to,
src_text, drifted).

1. **Normalize both docs** with the TCK-0005 canonicalizer (CRLF/BOM/trailing
   newline) so positions live in canonical space — the same space the mirror and
   hash see.
2. **Exact phase**, per comment (ordered by old position):
   - occurrences of `src_text` in new doc (two-pointer scan, `str::match_indices`).
   - pick the occurrence minimizing `|new_pos − old_pos|` (ties → lower position).
   - recompute `from/to` by walking line/char offsets (precompute a line-offset
     table per doc once per run).
3. **Fuzzy phase** (comments still unresolved): over windows of the same line
   count as the old span ±0 (v1; ±1 if results are poor in tests):
   - candidate score = normalized Levenshtein (`strsim::normalized_levenshtein`)
     between old span text and window text.
   - accept best score ≥ **0.8**; store it as the new `src_text`? **No** — keep the
     original `src_text` (the human's reference quote), update only positions;
     the fuzziness is recorded via a `fuzzy=true` marker in the report (not
     persisted; rendering uses range or drifted only).
4. **Unresolved** → `drifted=1`, positions stale (kept for archaeology),
   `target_revision` updated to the new doc hash (the anchor context is "last
   known state when it was still valid" — keep old hash instead? **Decision:
   keep the old `target_revision`** — it names the revision the positions belong
   to; that's its meaning per SPEC).
5. Drifted comments whose exact text **reappears** in a later edit: re-anchored
   again (drift is not terminal).

## Integration

Hook: inside TCK-0006's write pipeline, after content canonicalization, before
persist — same transaction as the content write (comment rows + doc row commit
atomically). `desc`/`spec` append: fast path — if old doc is a strict prefix of
new doc, all anchors pass through with unchanged positions (skip scanning).

Report appended to the mutation summary (TCK-0006 output):
`spec: 12 → 31 lines · hash 4f2a→9c11 · comments: 3 re-anchored (1 fuzzy), 1 drifted`

## Complexity

O(new_doc_len × longest_src) worst case for exact scans; personal scale fine.
Line-offset tables built once per doc per run, shared by all comments.

## Tests

- Insert-before / insert-inside-span (splits exact match → fuzzy or drift per
  threshold), delete-span, rename-word-inside-span, duplicate-text determinism,
  reappearing text un-drifts, prefix-append fast path equivalence with slow path.
- Golden: report line text.
- Property: re-anchoring is idempotent when doc unchanged (no-op run).
