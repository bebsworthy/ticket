## Result

`ticket plan` is `ticket stream`, with the same subcommands, rules and stored data. The output, messages, JSON (`no_stream`), API (`/streams`), live event (`stream`), web tab, sidebar, palette, skill and docs say streams; "plan" stays where it is the agent's own plan. `/<CODE>/plan` links and a remembered Plan view open Streams. Markdown format 34, SPEC 0.9.75, storage schema 28 unchanged. The `AGENTS.md` instruction block (v5) never named `plan`, so it keeps its version.

**After this lands:** re-run `ticket skill install` in other projects. Their installed skill still names `ticket plan`, which now exits 1.

## Decisions

### `stream claim` and `stream release` say the word once
The spec's table does not give these two lines. A literal rename would read `stream claim · stream A · claimed by …`; they read `stream claim · A · claimed by …`. Undo cost: low. Source: my call

### The "Todo in no stream" warning counts and then lists
`warning: 2 todo tickets are in no stream: …` replaces `unplanned`. JSON has `no_stream` in the same place and shape. Undo cost: low. Source: my call

### `# Streams · 3: …` drops the word "streams" after the count
As in the spec's table; an empty set is `# Streams · none — write them with …`. Undo cost: low. Source: approved spec

### Code names follow the feature, SQL does not
Modules, types, test ids and the fuzz target (`parse_streams`, with its seeds and CI matrix entry) are renamed; only the `plan_*` tables keep their names, as the spec decided. Undo cost: low. Source: approved spec

## Left out

- No alias for `ticket plan` and none for the old API paths (spec decision 1). A tab opened before the upgrade gets a 404 on the streams list until it is reloaded.
- There is no keyboard shortcut for Streams, as there was none for Plan: the palette and the sidebar are the ways in.
- TCK-f0k4 and TCK-p727 still name the Plan view (spec: renamed when picked up).
- ADRs, HISTORY and old changelog entries keep the old word.

## Checked

- `just check`: 1237 SPA tests; Rust 310 + 328 + 81 + 22 + 776 + 164 passed; goldens OK.
- `cargo test --features embeddings`: 337 + 348 + 81 + 22 + 776 + 171 passed.
- `just e2e`: 331 passed, 4 skipped. `just e2e-release`: 9 passed, 1 skipped. `scripts/e2e-loop.sh`: 44 steps. Perf leg: 12 passed. `cargo +nightly fuzz build parse_streams` builds (not run for time).
- New tests: `ticket plan …` is a usage error and writes nothing; the old `/plan` API routes answer 404; `/<CODE>/plan` is replaced with `/<CODE>/streams`, query kept; a stored `plan` view opens Streams; the palette reaches Streams.
- Looked at the Streams tab, sidebar and palette, light and dark, desktop and phone; no sideways scroll.
- Not covered: a tab of the old version left open against the new server.
