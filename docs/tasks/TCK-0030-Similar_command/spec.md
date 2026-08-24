# Spec — `ticket similar`

Reference: SPEC §6, Q-021 (M4, optional feature), TCK-0029 (index).

## Query path

```sql
-- candidates: all chunks except the target ticket's
SELECT ticket, source, chunk_idx, vec FROM embeddings WHERE ticket != ?1
```

Score per candidate ticket = max cosine(chunk_vec, target_chunk_vec) over the
cartesian of its chunks × target chunks (target's own chunks: title + desc +
spec, same weights as index time — uniform v1; a `title` boost is a tunable
constant if fixture ranking disappoints, decided by test not speculation).

Cosine: precomputed norms at index time (store norm alongside BLOB) → dot
product loop in Rust; 10k × 384 f32 is comfortably <10 ms.

## Output

```
similar to TCK-0042 (mirror sync) · top 5 of 41

| # | Score | ID | Title | Shares |
|---|---|---|---|---|
| 1 | ▓▓▓▓▓▓▓▓░░ 0.81 | TCK-0017 | Mirror auto-import | theme: mirror-sync |
| 2 | ▓▓▓▓▓░░░░░ 0.52 | TCK-0011 | Drift detection… | theme, release 1 |
```

- Score bar: 10-char unicode block (token-lean, git-friendly).
- `Shares`: theme and/or release equality markers when present.
- Stale-index line when any scored ticket (or the target) has
  `revision != embedded_revision`: `⚠ index stale for 3 tickets — ticket index
  build` (warning, not refusal).
- `--json`: `[{id, score, title, theme, release, stale}]`.

## API twin

`GET /api/tasks/:id/similar?limit=` → same JSON (feature-gated route: 501 when
built without, envelope error carrying the hint). No UI consumption mandated
in M4 — the route exists for the future board "related by meaning" popover.

## Guardrails

- Feature off → command hidden + invoked-anything path prints the build-feature
  hint (TCK-0029 contract).
- Index empty / model missing → `Err(Invalid)` with the exact remedy command.
- Tombstoned candidates excluded structurally (their chunks were removed at
  delete time — TCK-0029).

## Tests

- Fixture ranking sanity: 5 hand-written related/unrelated tickets, expected
  ordering asserted (allow score ties tolerance, order strict).
- Duplicate-description ~1.0; self-exclusion; `--limit`; stale warning fires
  exactly when revisions diverge; 501 envelope for feature-off server build.
