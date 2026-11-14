# Spec — Comments: model and CLI

Reference: SPEC §4.2 (object, anchoring, author-blind), Q-034 (never in mirror).

## `comment add`

```
ticket task TCK-0x6j comment add --target spec --from L3-C1 --to L6-C270 <<< "text…"
```

- Parse `L(\d+)-C(\d+)` (1-based both; C counts **chars**, not bytes — document
  positions defined on `char_indices`).
- Validate: 1 ≤ L ≤ line count; within line L, 1 ≤ C ≤ line_len+1; from ≤ to
  lexicographically (L,C); target doc non-empty.
- Extract `src_text` from the stored document at that range; if the user also
  supplies `--src-text` and it mismatches extraction → warning, extracted value
  wins (positions are hints, extraction is truth — SPEC §4.2 in reverse).
- Store `target_revision` = current `desc_hash`/`spec_hash` of that doc.
- Output: the rendered comment block (same partial `task show` uses).

## Lifecycle commands

- `close <cid>` / `reopen <cid>`: status toggle; output one line
  `c-000123 closed (spec @L3-C1→L6-C270)`.
- `edit <cid>`: text from stdin (or `--text`); updates `date` to now (keep
  original creation date — schema has one `date`; add `edited_date` column in a
  v2 migration if rounding shows need; v1: date = last touch, documented).
- `remove <cid>`: sets `deleted_at` (soft — SPEC ethos); `--all` visibility flag
  mirrors tickets.

## Rendering (extends TCK-4ab4 contract → MD_FMT_VERSION stays 1, additive
section only appears when comments exist)

```
## Comments on spec

> "The cat jumps on the table"  (L3-C1 → L6-C270 · @9c11 · drifted=false)

This contradicts the constraint in PRJ-0007.  · open · 2026-08-24 12:00
```

Closed comments: collapsed summary line
`closed comments on spec: 2 (c-000124, c-000131)`. Drifted: replace range with
`(drifted · @9c11)` and no quote — visible state, never an error (SPEC §4.2).

`comment list [--target …] [--status open|closed]` → compact table
(id, target, range, status, first 50 chars of text).

## Invariance rules (tested)

- comment add/close/reopen/edit/remove: `desc_hash`, `spec_hash`, `revision`
  unchanged (revision excludes comments — TCK-s7y9); `modified_at` of the ticket
  **does** bump (human-relevant activity); no `mirror_state` rows touched.
- Soft-deleted ticket: comment ops refuse (`--all` hint) except `list`.

## Tests

- Range validation matrix incl. exact-bounds acceptance and off-by-one rejection.
- Char-vs-byte position test with multibyte unicode docs.
- Extraction-overrides-supplied-src_text warning path.
- Rendering goldens: open/closed mix, drifted flag formatting, empty docs.
