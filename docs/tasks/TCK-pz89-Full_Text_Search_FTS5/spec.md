# Spec — Full-text search (FTS5)

Reference: SPEC §6 (`search`), TCK-gkaq (bundled FTS5 build).

## Index design

External-content-style table maintained **app-side** (no triggers — all writes
already funnel through the store layer):

```sql
CREATE VIRTUAL TABLE fts USING fts5(
  ticket_id UNINDEXED,   -- join key, one row per (ticket, source, line-ish chunk)
  source UNINDEXED,      -- 'title' | 'desc' | 'spec' | 'comment' | 'question'
  body,
  tokenize = 'unicode61 tokenchars ''-'' ''_'''
);
```

- tokenizer: `unicode61` with `-` and `_` as token chars so `PRJ-0042`,
  `kebab-case`, `snake_case` match as single tokens (acceptance requirement);
  plus `remove_diacritics 1`.
- Chunking: description/spec split on blank lines (paragraph chunks ≤ ~2 KB,
  hard-split longer); each comment and question is one row; title one row.
- Maintenance: `reindex_ticket(tx, id)` = `DELETE FROM fts WHERE ticket_id=?` +
  re-insert, called in the same transaction as any write that touched searchable
  text (title/desc/spec/comment/question ops). Soft delete removes rows; restore
  reindexes. `ticket sync --reindex` (audit flag) rebuilds all — repair hammer.

## Query path

- Input is passed to FTS5 `MATCH` nearly verbatim (power users get FTS5 syntax:
  `"exact phrase"`, `OR`, `foo*`, `spec:bar` column filter composes with
  `--scope` by ANDing column lists). Bare `-` prefix (NOT) documented in help.
- `--scope` maps to allowed `source` values; `all` = no filter.
- Ranking: `bm25(fts)` (title rows boosted by weighting: title 5.0, others 1.0
  via the bm25 column-weight args), group by ticket taking the best row.
- Deleted excluded structurally (rows absent from the index).

```sql
SELECT ticket_id, source, snippet(fts, 2, '«', '»', '…', 24) AS sn, bm25(fts) r
FROM fts WHERE fts MATCH ?1 AND source IN (?2..) 
ORDER BY r LIMIT ?n;
```

## Output

```
search "zorglub smurf" · 3 matches (limit 10)

| ID | Title | Best hit |
|---|---|---|
| TCK-0x6j | Implement the smurf… | desc: …the «zorglub» needs a «smurf» because… |
```

One row per ticket, `source:` prefix on snippet, `«»` markers (rare in prose,
grep-friendly). `--json`: array of `{id, score, hits:[{source, snippet}]}`.

## Tests

- Tokenizer: `PRJ-0042`, `TCK_0001`, diacritics, CJK baseline (unicode61 splits
  CJK per-char — acceptable v1, noted in help).
- Scope + column-filter composition; phrase vs prefix; NOT syntax.
- Maintenance: every mutation op from TCK-5qdz/0006/0013/0015 followed by search
  reflects it (property test: index rows ≡ renderable content).
- Deleted/restore cycle; `--reindex` idempotent and equivalence with incremental.
