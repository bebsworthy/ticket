---
id: TCK-qhck

title: 'Table-driven CLI error-contract matrix (exit code × stream × --json envelope)'

status: done
closed: 2026-11-15T19:42:26Z
status_changed: 2026-11-15T19:42:26Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: [TCK-5cra]

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified 2026-11-15, probed in a hermetic world)

- Errors are checked one at a time: `.stderr(contains(..))`, with only 25 `stdout` empty asserts across the `*_cli.rs` files. Nothing sweeps the contract: markdown errors go to stderr with stdout empty; `--json` errors put the envelope on stdout with stderr empty; the exit code is the same in both modes.
- Probed but never asserted through the binary. All of these behave correctly today:
  - `task <ID> update` with `{bad` → exit 1 `invalid`, "patch is not valid JSON: …";
  - `question add` with `nope` → exit 1 `invalid`, "line 1: …";
  - `task notanid` → exit 1 `not-found`.
- `move todo --top --bottom` is only checked in-process (`cli_tree.rs:205`, `is_err()`). Through the binary it exits **2**, plain clap text.
- **Usage errors ignore `--json`.** `ticket --json bogus` and `--json task <ID> move todo --top --bottom` print clap text on stderr with stdout empty, exit 2, and no envelope. This is unpinned, and it is a second contract question beyond the exit code (filed on this ticket).
- `task_cli.rs:279-282` checks the `changed:` lines with `contains`, so extra or misordered lines pass.
- Existing error matrices that fold in here: `task_cli.rs:306-351`, `links_cli.rs:423 link_error_matrix`, `theme_cli.rs:191 theme_add_error_matrix`, and `cli_exec.rs:230-271` (`unknown_command_exits_2`, `unknown_flag_exits_2`, `project_flag_without_value_exits_2`, `list_open_conflicts_with_closed_exits_2`). **TCK-p9cs leaves these alone; they belong to this ticket.**

## Scope

**In:** `tests/cli_errors.rs` (a generated usage sweep plus a curated domain table), folding in the matrices above, and exact-line asserts on change summaries.

**Out:** changing any exit code or error output in `src/`. If q-1tyvc2j picks remapping or q-0kpz5af picks envelopes, that source change gets its own ticket, and this ticket's constants flip in the same diff. Out too: needs-attention (exit 2) domain flows, which are already covered in `sync_cli`, `duplicate_ids` and `checkout`.

## Design

Built on the TCK-46ek harness (`World`, `Cli`, `Out`). The decision points are two constants:

```rust
/// q-1tyvc2j: clap usage errors. Today: 2 (shared with needs-attention).
const USAGE_EXIT: i32 = 2;
/// q-0kpz5af: does `--json` wrap a usage error in the envelope? Today: false.
const USAGE_JSON_ENVELOPE: bool = false;
```

The test reads both answers only through these constants, so the spec works under either answer. **Recommended default:** pin today's behavior (2 / no envelope) now, and let the decision flip the constants together with the source change. One world is shared per test: an initialized project, one ticket `T`, and one successful mutation so the bootstrap marker is set.

1. **Usage sweep, generated.** For every path in `ticket::cli::live_command_paths()`, with `<ID>` replaced by `T`, run `<path> --no-such-flag` in two modes, plain and with `--json` prepended at the root. Assert:
   - the exit code equals `USAGE_EXIT`;
   - stderr starts with `error: unexpected argument '--no-such-flag'`;
   - stdout is empty, or is an envelope with `code: "usage"` when `USAGE_JSON_ENVELOPE` is true.

   Add hand rows for the conflict and missing-value shapes: `move --top --bottom`, `list --open --closed`, `--project` with no value, an unknown root command, and `task` with no args.
2. **Domain table, curated.** Each row is `(args, stdin: Option<&[u8]>, code: &str, msg: &str, mutating: bool)`, and each runs in both modes:
   - **markdown:** exit 1, stdout empty, stderr `error: …` containing `msg`;
   - **`--json`:** exit 1, stderr empty, stdout exactly one line of `{"ok":false,"error":{"code":code,"message":…msg…,"details":…}}`.

   For mutating rows, `common::api::dump_db` and `dump_mirror_tree` must be byte-equal before and after.

   The rows cover at least:
   - `task`: `notanid`; `new ""`; `new --status bogus`.
   - `update`: malformed JSON, empty stdin, unknown key, wrong type.
   - `move bogus`; `claim` with no actor.
   - `desc`/`spec set`: empty stdin, non-UTF-8 input.
   - `comment add`: out-of-range anchor; `comment close|reopen|edit|remove` with an unknown cid.
   - `question add` with malformed JSONL; `question answer|approve|resolve|reopen` with an unknown qid.
   - `link add` to self; `link remove` of a missing edge.
   - `asset add` of a missing file; `asset get|remove a-009999`.
   - `delete --purge` without a tty and without `--yes-purge`; `restore` of a live ticket.
   - `list --status bogus`; `order set` with bad input; `next --stream nope`.
   - `plan set` with malformed input; `plan claim|release nope`.
   - `search` with more than 32 terms.
   - `theme add` with a bad slug; `theme rename|delete` of an unknown slug.
   - `project show|unregister NOPE`; `project register` of a missing path.
   - `sync --keep-file` of a missing path.
   - `init <CODE> --path $HOME` (home refusal).
   - `similar`/`index` in the default build: `not-implemented`, the live use of that kind (`error.rs:100`).

   Rows that need an actor (`plan claim`, `next --claim`) set one with `.actor()`, so they reach the domain check.

   The implementer copies `code`/`msg` from the current behavior. Mismatches are bugs to report, not to bless.
3. **Coverage guard.** Every leaf command path, with group nodes excluded, must have at least one domain row or appear in `const NO_DOMAIN_ERROR: &[&str]` (`version`, `serve`, `skill install`, `skill uninstall`, `task <ID> brief`/`links`, if they really have none). The test fails on any path in neither, so a new command needs a row.
4. **Change summaries.** Replace `task_cli.rs:279-282` with whole-block equality of the `changed:` lines. Normalize the `closed:` timestamp with `common::api::normalize_timestamps`.
5. Delete the folded tests listed under Problem.

## Contract impact

None while the defaults hold. Tests only, no golden or `MD_FMT_VERSION` move. If a decision changes behavior, its source ticket carries the SPEC §6 exit-code text, the CHANGELOG line and the CONVENTIONS line 230 ("documented overlap") update.

## Acceptance criteria

- The usage sweep covers every `live_command_paths()` entry in both modes.
- The coverage guard passes with an explicit, reviewed `NO_DOMAIN_ERROR` list.
- Every domain row asserts both modes, the same exit code, and both streams; mutating rows assert nothing was written.
- The folded tests are gone, and `cargo test` counts the new rows in their place.
- The suite takes under 3 s. Spawns cost about 4 ms each (measured), and the suite makes about 250.

## Gates

`just check` and `cargo test --features embeddings`. In the feature build, the `similar`/`index` rows need a cfg: they are real commands there.

## Risks / open points

- Blocked by TCK-46ek. If that slips, start on a local `World` copy and migrate later.
- The lazy pre-flight (`mirror_meta`, bootstrap marker) may write on a failing mutation. The setup's first successful write avoids that. If `dump_db` still differs, that is a real finding: report it, don't mask it.

## Decision (q-1tyvc2j, q-0kpz5af, answered)
Usage errors exit 1, and under `--json` they emit a usage envelope. That source change lands first in TCK-pcmt. This matrix then pins it: `USAGE_EXIT = 1`, `USAGE_JSON_ENVELOPE = true`.
