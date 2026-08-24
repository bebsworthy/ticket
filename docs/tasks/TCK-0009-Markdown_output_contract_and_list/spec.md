# Spec — Markdown output contract and list

Reference: SPEC §6 (sketch + contract), Q-020 (format is a contract).

## `show` layout (frozen order)

```
# TCK-0042 · Implement the smurf in the zorglub      [DOING]

theme: user-experience · release: 2 · created 2026-08-24 · modified 2026-08-24 12:30
blocks: TCK-0031 (title…), TCK-0033 (title…) · blocked-by: TCK-0010 (title…)
related: TCK-0007 (title…)
open questions: 2 (q-000045, q-000049) · open comments: 1 · revision: e0f5aa42

## Description
<raw description markdown>

## Comments on description        ← M2: only when comments exist
## Spec summary                   ← spec line count + hash; full body via `spec get`
```

Rules: status uppercased in brackets; empty relations omitted entirely (no empty
`related:` lines); dates as `YYYY-MM-DD` in headers, full ISO only in `--json`;
titles in link lists truncated to 40 chars.

## `list` layout

```
| ID | Status | Title | Theme | Rel |
|---|---|---|---|---|
| TCK-0001 | todo | Rust workspace and CLI scaffold | core | 1 |
…(50 of 137 — use --limit/--status to narrow)
```

Default scope: `deleted_at IS NULL` **and** status in open group; `--all` disables
both. Ordering: `num ASC`. `--limit` default 50, `0` = unlimited. Filters compose
with AND; `--status` repeatable and accepts the group words `open`/`closed`.

## Contract governance

- `pub const MD_FMT_VERSION: u32 = 1;` in `render/mod.rs`; included in
  `ticket version --json` as `{"md_fmt": 1}`.
- Golden files: `crates/ticket/tests/golden/{show,list,…}.md` generated from a
  fixture DB (committed). CI: render → byte-compare. Changing any golden file in
  a PR requires `MD_FMT_VERSION` bump in the same PR (test asserts the pair by
  grepping the diff — simple check script).
- Escape hatch stays: `--json` output is *not* contractual in shape but is
  versioned alongside (`json: envelope v1`).

## Tests

- Golden: show (empty/full relations, deleted banner), list (default, filters,
  truncation hint), mutation feedback lines from TCK-0004/0006 (`changed:`,
  hash summary).
- Determinism: render twice from two connections → identical bytes.
- Filter matrix incl. invalid status value error text.
