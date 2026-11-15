---
id: TCK-pcmt

title: 'CLI usage errors: exit 1 and a --json usage envelope'

status: done
closed: 2026-11-15T19:28:42Z
status_changed: 2026-11-15T19:28:42Z

theme: cli

release:

created: 2026-11-15T17:18:44Z

blocks: [TCK-qhck]

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem
Clap usage errors (unknown command/flag, conflicting flags such as `move --top --bottom`, missing args) exit **2**, the same code as needs-attention (drift, unresolved sync). An agent can't tell a typo from drift. Under `--json` they print plain clap text on stderr with **empty stdout** and no envelope, so an agent parsing stdout gets nothing.

Decided on TCK-qhck (q-1tyvc2j, q-0kpz5af):
- usage errors exit **1**; exit 2 means only needs-attention;
- under `--json`, usage errors emit `{"ok":false,"data":null,"error":{"code":"usage","message":…,"details":{…}}}` on stdout.

## Scope
- In: the CLI entry point (clap `try_parse` instead of `parse`). Map `ErrorKind::DisplayHelp` / `DisplayVersion` to exit 0 with today's output, unchanged. Map every other clap error to a `TicketError` of a new kind `Usage` (code `usage`), giving exit 1. The markdown mode keeps clap's rendered text on stderr, so the human UX is unchanged apart from the exit code. Detect `--json` by scanning argv, because parsing failed; it may sit anywhere, including after a stage-two `task <ID>`. Both parsers are covered: the root parser and the stage-two `task <ID> …` parser.
- In: SPEC §6 exit-code table and envelope section; a CHANGELOG line; the error-code list.
- Out: changing any non-usage error.

## Contract impact
- This is a frozen-contract change: exit codes are SPEC §6.
- Update any golden that pins a usage-error exit or output, and bump `MD_FMT_VERSION` in the same diff if a golden changes (`scripts/check-goldens.sh`).
- Tests asserting exit 2 for usage errors must flip: `cli_exec.rs:230-264` and the `purge` clap check in `task_cli.rs`.
- Grep for `.code(2)` / `code: 2` near usage cases.
- `e2e-loop.sh` and the skill/agent docs: check whether any text tells agents "exit 2 = usage".

## Acceptance
- `ticket bogus`, `ticket task X move --top --bottom` and `ticket list --open --closed` exit 1. Their stderr carries the clap text, and stdout is empty in markdown mode.
- With `--json` anywhere in argv, the same commands exit 1 with the usage envelope on stdout and empty stderr.
- `--help` and `--version` still exit 0 with unchanged output.
- Exit 2 is reachable only from needs-attention paths.
- SPEC §6 and CHANGELOG are updated.

## Gates
`just check`, `cargo test --features embeddings`, and `e2e_loop`.
