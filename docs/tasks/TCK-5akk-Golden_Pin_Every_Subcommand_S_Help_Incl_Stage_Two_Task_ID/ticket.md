---
id: TCK-5akk

title: 'Golden-pin every subcommand''s --help (incl. stage-two task <ID> …)'

status: done
closed: 2026-11-15T19:12:37Z
status_changed: 2026-11-15T19:12:37Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified 2026-11-15)

- Only the root help is pinned: `render_golden.rs:813 golden_root_help`, which renders `Cli::command().render_help()` into `root-help.txt` / `root-help-embeddings.txt`.
- `cli_exec.rs:60 every_named_subcommand_help_succeeds` hard-codes 26 paths and checks only `contains("Usage:")`.
  - The list misses `order`, `order get|set`, `next`, `plan release|clear`, and the hidden `index`, `index status|build`.
  - It also misses every stage-two path: 40 pages, from bare `task <ID>` down to `asset remove`.
  - Its comment says stage-two help "is covered separately below". It is not covered anywhere. Stage two has its own parser (`TaskTarget`, `cli/mod.rs:530`) and its own usage-line wiring (`bin_name`, `override_usage`), and none of that output is pinned.
- `cli_exec.rs:35 root_help_lists_every_top_level_command` is a list of `contains` checks that the root golden already covers.
- The walker already exists: `cli::live_command_paths()` (`cli/mod.rs:926`) covers the full tree, stage two included, and skips `GIT_PLUMBING`.
- **Correction to the draft:** the inline byte pins in `mirror.rs:322/414/522` are `ticket.md`/`questions.md` **mirror** bytes, not CLI markdown. SPEC's changelog says repeatedly that mirror-format changes (TCK-0130, 0133, 0135) are "CLI markdown unchanged: no golden or `MD_FMT_VERSION` move". Moving them into `golden/` would put the mirror format under `MD_FMT_VERSION`, which is a contract change. The other cited pins are partial `contains` checks, not byte pins: `board_rank.rs:132` and `mirror_layout.rs:172`. See the question on this ticket. The default is that they stay inline.

## Scope

**In:** a golden for every help page in the live tree, the test that generates it, deleting the two subsumed `cli_exec` tests, and a binary-level smoke check.

**Out:** rewording any help text (the pages are pinned as they render today, including internal ticket references in the hidden `index`/`similar` about text); the mirror byte pins (see the question).

## Design

- **One concatenated golden**, `tests/golden/help-tree.txt`. For each path in `live_command_paths()`, minus the root (already `root-help.txt`), in walk order:
  - a header line `===== <path> --help =====`, with `<ID>` spelled literally;
  - the help bytes, trimmed at the end;
  - one blank line.

  One file catches added *and* removed commands without an orphan check, and it shares the existing `check_or_bless` bless path.
- **Rendering in-process**, in `render_golden.rs golden_help_tree`, the same way the binary does it:
  - root paths: `Cli::try_parse_from(["ticket", …, "--help"])`;
  - stage-two paths: `try_parse_task_target(&["TST-0001", …, "--help"])`, with `<ID>` replaced by any id because the help never prints it.

  Take `err.render().to_string()` and assert `err.kind() == DisplayHelp`. Do not call `render_help()` on a sub-command: without `build()` it loses the propagated `bin_name` and usage line.
- **Feature leg:** bless under both `cargo test` and `cargo test --features embeddings`. If the two trees differ, pin `help-tree-embeddings.txt` the way the root does (cfg switch). If they are identical, keep one file. Expected: identical, because only the root lists hidden commands differently.
- **Binary smoke** in `cli_exec.rs`, one test: the real binary's `ticket --help` stdout equals `root-help.txt`, and `ticket task TST-0001 comment add --help` stdout equals its `help-tree.txt` section. This proves the stage-one capture hands `--help` to stage two.
- **Delete** `cli_exec.rs:35` and `:60`. Optionally fold help-only `contains` probes into the golden when the test asserts nothing else (`theme_cli.rs:331,519`, `import_cli.rs:567`, `task_cli.rs:893`). Keep the mixed tests and the hidden-from-root tests (`similar_cli.rs:80`).

## Contract impact

- **`MD_FMT_VERSION`: the value does not bump. It stays `10`.** No output changes; the pins only freeze bytes that already ship. That follows the additive precedents in `render/mod.rs` (TCK-0016, 0064, 0106).
- **However, the diff must touch a line containing `MD_FMT_VERSION` in `src/render/mod.rs`.**
  - `scripts/check-goldens.sh` does not tell new golden files from changed ones. `git diff --name-only $BASE -- golden/` lists added files: untracked files are invisible, but once staged or committed they count.
  - Its pair check, `grep '^[+-].*MD_FMT_VERSION'`, accepts any changed line that mentions the name.
  - So add a "TCK-5akk pins every help page; no render changes; MD_FMT_VERSION stays `10`" paragraph to the constant's doc block. That is the established paired-marker form. Leaving it out fails `just check` and CI.
- **SPEC §6** (line 538): "every `--help` page is golden-pinned (`help-tree.txt`)". Add a SPEC history entry and a `CHANGELOG.md` line. From then on, rewording any subcommand's help moves a golden, and therefore needs the `MD_FMT_VERSION` line touch. That is the intended contract tightening.
- **CONVENTIONS** (line 37-42): the bless command now re-pins `help-tree.txt` as well.

## Acceptance criteria

- `help-tree.txt` holds one section per `live_command_paths()` entry except the root: currently 75 (35 root-tree pages including hidden `similar`/`index*`, plus 40 stage-two pages).
- Adding a clap subcommand or flag without re-blessing fails `cargo test --test render_golden`.
- The `task <ID> comment add --help` section is byte-equal to the binary's stdout (smoke test).
- `cli_exec.rs` has neither of the two deleted tests. `scripts/check-goldens.sh` passes on the branch.

## Gates

`just check` (which includes `check-goldens`) and `cargo test --features embeddings`.

## Risks / open points

- Pinning freezes awkward text, such as the hidden `index`/`similar` about lines naming TCK-0029/Q-021. Cleaning that up is a separate ticket and needs a re-bless plus the marker.
- Help wording becomes a contract. Contributors will need the bless step more often, so the CONVENTIONS note must be clear.

## Decision (q-p75zr9n, answered)
Move the mirror byte pins (`mirror.rs golden_ticket_md_*`, questions.md placeholder) under `tests/golden/mirror/`, and extend `MD_FMT_VERSION` governance to the mirror format with a SPEC §5.2 note and a CHANGELOG line. This is in scope and overrides the "leave inline" default above.
