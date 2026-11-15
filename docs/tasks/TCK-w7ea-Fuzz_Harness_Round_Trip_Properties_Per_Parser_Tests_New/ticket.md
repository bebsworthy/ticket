---
id: TCK-w7ea

title: 'Fuzz harness: round-trip properties, per-parser tests, new targets'

status: backlog
closed:
status_changed: 2026-11-15T11:35:23Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank: 6422528
---

# Description

## Problem
`tests/fuzz_parsers.rs` is mostly a no-panic check:
- A successful parse is ignored (`Ok(_) => {}`); no `parse_ticket_md(render_ticket_md(t)) == t` over generated tickets (round-trips exist only for history fold, discussion log, themes).
- The positional-error property `positioned_or_known` (`:231`) accepts any message containing "line".
- One serial test, 116 s in debug — the slowest test in the suite; merge runs only every 8th iteration, discussion/themes every 4th (`:290,321,347`); inputs truncated to 4096 bytes, seeds tiny (one synthetic ticket, one log).
- Parsers with no fuzzing: `task::parse_patch` (stdin JSON), `questions::parse_batch` (JSONL), `plan::parse_plan` (SPEC promises round-trip with `ticket plan`), `comments::Anchor::parse`, search query rewrite / `search.rs:386 title_query` ("never an error" — ready-made property: MATCH never errors), `discussion::parse_log`, `mirror::themes::parse`, `purged::parse_line`, `git_state::parse_packed_refs`/HEAD, config/registry TOML.

## Fix
- One `#[test]` per parser (parallel), ~1e5 iterations by default, 1e6 under `--ignored`/release.
- Structured-ticket generator (proptest or hand-rolled) → render → parse → equality; same for plan and discussion.
- Tighten the position check to serde_yaml's `at line N column M` shape or a structured field.
- Add properties for the parsers above (title_query: generated MATCH never errors against a real FTS table).
- Mirror the most valuable ones as cargo-fuzz targets.

## Acceptance
- `cargo test --test fuzz_parsers` default run < 30 s debug, parallel.
- Round-trip property for ticket.md over generated tickets passes.
- Each listed parser has at least a no-panic + one semantic property.
