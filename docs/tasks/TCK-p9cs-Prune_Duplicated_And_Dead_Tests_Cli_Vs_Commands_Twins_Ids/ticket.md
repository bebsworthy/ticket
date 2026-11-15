---
id: TCK-p9cs

title: 'Prune duplicated and dead tests (_cli vs _commands twins, ids, status walk)'

status: done
closed: 2026-11-15T12:52:55Z
status_changed: 2026-11-15T12:52:55Z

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

Several scenarios are tested at both the in-process tier (`*_commands.rs`, `*_with` cores) and the spawned tier (`*_cli.rs`). The `_cli` copies re-assert the same output bytes instead of testing the binary wiring. Pairs checked by name and body:

- **comments:** `comments_cli.rs:228/675/718` ↔ `comments_commands.rs:175/549/595` (src-text mismatch, soft-deleted ticket, unknown cid).
- **task:** `task_cli.rs:417/442/515` ↔ `task_commands.rs:320/473/569+617` (edit outside a tty, delete/restore round trip, purge confirmation).
- **links:** `links_cli.rs:126/201/294` ↔ `links_commands.rs:166/200/262` (sugar spellings, 2-cycle and 4-cycle warnings). The `_cli` copies also assert DB rows: keep that part.
- **content:** `content_cli.rs:106/240/289/343` ↔ `content_commands.rs:136/328/210/275` (round trip, append separator, empty stdin, non-UTF-8 input).
- **theme:** `theme_cli.rs:413/449` ↔ `theme_commands.rs:217/273`.
- **skill:** `skill_cli.rs:166/199` ↔ `skill.rs:437/398` (JSON report, double install).

Engine-level duplicates:

- `tests/ids.rs:26` re-runs `src/ids.rs:218 suffix_len_thresholds`: the same 7 pairs.
- `tests/ids.rs:133/147` (`canonical_case_and_shapes`, `dir_name_parse_matrix`) are **supersets** of the unit tests `shapes`/`canonical_case`/`dir_ids` (`src/ids.rs:237-270`).
- `task_store.rs:79` re-checks `ids.rs:76` (seeded allocation determinism) and also packs suffix length and legacy formatting into one test.
- `store.rs:321` is a subset of `task_store.rs:166` (concurrent allocation race).
- **Correction:** `status_changed.rs` (17 tests) and `status_history.rs` (19 tests) are **not** duplicate suites. Only their transition walks overlap: `status_changed.rs:158` ↔ `status_history.rs:187`. The rest are distinct import and adoption rules.

Subsumed tests:

- `cli_exec.rs:282 ticket_project_env_does_not_break_parsing` is a subset of `:292`.
- `scripts/e2e-loop.sh:282-285` (the `migrate ids` step) repeats `cli_exec.rs:104 migrate_command_is_removed`.

Dead code:

- `envelope.rs:53` tests `TicketError::not_implemented` (`error.rs:88`), which has **no caller**.
- **Correction:** `ErrorKind::NotImplemented` itself is **live**. `embeddings_feature_missing` (`error.rs:100`) answers `similar`/`index` with it in default builds. Delete only the constructor and its test, not the kind.

## Scope

**In:** the deletions and merges below, plus the tier rule in ARCHITECTURE §6.

**Out:**

- **Renames** (`board_order_cli.rs`→`_commands`, `claim.rs`→`claim_cli`): TCK-q9f7 renames every file into `cli/<command>.rs` / `engine/<module>.rs`. Renaming twice is churn, so q9f7 picks the names.
- **Error matrices** (`task_cli.rs:306-351`, `links_cli.rs:423`, `theme_cli.rs:191`, `cli_exec.rs:230-271`): TCK-qhck folds these into `cli_errors.rs`. Do not touch them here.

## Design

1. **Tier rule** in ARCHITECTURE §6, short paragraph:
   - store tests (`*_store.rs`) own SQL and invariants;
   - `*_commands.rs` (in-process `*_with` cores) own output bytes and behavior;
   - `*_cli.rs` (spawned) own wiring only: argv parsing, stdin, exit code, which stream, the `--json` envelope, and TTY/env behavior that only a process shows.
2. **Twins.** For each `_cli` twin listed above, either delete it or cut it down to the wiring that the `_commands` side cannot show. Examples: the exit code of edit-outside-a-tty (2), stderr-vs-stdout for the src-text warning, DB rows after sugar spellings. Byte asserts on markdown stay only in `_commands`.
3. **ids:**
   - move the richer `canonical_case_and_shapes` and `dir_name_parse_matrix` matrices into the `src/ids.rs` unit tests, replacing `shapes`/`canonical_case`/`dir_ids`;
   - delete `tests/ids.rs:26`, keeping the unit `suffix_len_thresholds`;
   - `tests/ids.rs` keeps only the store-backed allocation tests (`:41`, `:76`, `:106`).
4. **task_store.rs:79:** drop the determinism half (already `ids.rs:76`). Keep "never all-digit" and move the `format_ticket_id` legacy-width asserts into the `src/ids.rs` unit tests. **store.rs:321:** delete.
5. **Status walk:** merge `status_changed.rs:158` and `status_history.rs:187` into one table-driven test in `status_history.rs`. Each step is `(write, expected status, restamped?, history appended?, closed_at state)`, and every step asserts all three columns. Delete the two originals.
6. **Delete:** `cli_exec.rs:282`; the e2e-loop `migrate ids` step; `TicketError::not_implemented` together with `envelope.rs:53` (update the `lib.rs:10` doc mention).

**Order:** land this before or alongside the TCK-46ek migration, so fewer `_cli` tests need porting. There is no hard dependency.

## Contract impact

None. No golden, CLI or SPEC change; removing a dead constructor changes no output. Docs: ARCHITECTURE §6 (the tier rule).

## Acceptance criteria

- Each pair above has at most one byte-level assert, on the `_commands` side. A surviving `_cli` test asserts something the `_commands` side cannot show.
- `grep -rn 'fn not_implemented' crates/ticket/src` is empty, and `ErrorKind::NotImplemented` still exists.
- One status-walk test covers stamp, history and `closed_at` together.
- Coverage does not drop: every deleted assert has a surviving equivalent. The PR description lists each deletion beside the test that keeps it covered.
- `cargo test` wall time does not grow. Record it before and after.

## Gates

`just check`, `cargo test --features embeddings`, and `scripts/e2e-loop.sh` (the loop is edited).

## Risks / open points

- Some `_cli` twins catch real wiring bugs, such as stdin handling or a non-tty probe. When unsure, cut the test down rather than delete it.
- Conflicts with TCK-qhck and TCK-46ek, which edit the same files. Sequence the PRs; don't run them in parallel.
