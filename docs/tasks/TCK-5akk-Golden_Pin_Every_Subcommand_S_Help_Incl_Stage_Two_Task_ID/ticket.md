---
id: TCK-5akk

title: 'Golden-pin every subcommand''s --help (incl. stage-two task <ID> …) and move stray byte pins into golden/'

status: backlog
closed:
status_changed: 2026-11-15T11:35:23Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank: 6160384
---

# Description

## Problem
- Only the root `--help` is golden-pinned (`render_golden.rs:813`). The stage-two `task <ID> …` help has its own parser and no coverage at all; `cli_exec.rs:61-62` says it's "covered separately below" — it isn't. That loop checks only `contains("Usage:")` over a hard-coded 26-path list that misses `order`, `next`, `plan release|clear` and every stage-two path.
- Inline ticket.md byte expectations live outside `tests/golden/` (`mirror.rs:322+ golden_*`, `mirror_layout.rs render_drops_…`, `board_rank.rs:132`), so `check-goldens.sh` / `MD_FMT_VERSION` governance never sees them.
- `cli_exec.rs:35 root_help_lists_every_top_level_command` is subsumed by the root golden (and weak).

## Fix
Generate the path list by walking `Cli::command()` recursively plus the stage-two tree; write one golden per help page (`tests/golden/help/<path>.txt`) with a bless mode. Move the inline byte pins into `golden/`. Delete the redundant root-help test. Contract change: goldens + `MD_FMT_VERSION` in the same diff (no output change expected, only new pins).

## Acceptance
- Adding a subcommand without a golden fails the suite.
- Every help page, including `task <ID> comment add --help`, is pinned.
- `scripts/check-goldens.sh` sees the moved byte pins.
