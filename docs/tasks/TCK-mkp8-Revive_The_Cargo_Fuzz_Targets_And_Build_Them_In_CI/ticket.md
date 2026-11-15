---
id: TCK-mkp8

title: Revive the cargo-fuzz targets and build them in CI

status: backlog
closed:
status_changed: 2026-11-15T11:35:23Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: [TCK-w7ea]

related: []

parent: TCK-k2c1

rank: 6356992
---

# Description

## Problem
`fuzz/fuzz_targets/frontmatter_yaml.rs:1` reads `#![no_main();` — a syntax error. `fuzz/` is excluded from the workspace (`Cargo.toml` `exclude = ["fuzz"]`) and no CI job or justfile recipe builds it (`fuzz/Cargo.toml:13`), so it rotted unnoticed. No corpus / regression-input dir exists.

## Fix
- Fix the target; `cargo +nightly fuzz build` all five.
- CI job: `cargo +nightly fuzz build` on every push (cheap), plus a scheduled (nightly/weekly) `cargo fuzz run <t> -- -max_total_time=60` per target; upload crashes as artifacts.
- `just fuzz [target] [secs]` recipe.
- `fuzz/corpus/<target>/` seeded from goldens and fixtures; any crash found gets a file in a regression dir replayed by the stable harness.
- Drop or merge `parse_spec_md` (only a UTF-8 check the stable harness already covers).

## Acceptance
- CI fails if a fuzz target stops compiling.
- Scheduled run exists and is green for 60 s/target.
