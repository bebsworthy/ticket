---
id: TCK-qhck

title: 'Table-driven CLI error-contract matrix (exit code × stream × --json envelope)'

status: backlog
closed:
status_changed: 2026-11-15T11:35:23Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank: 6225920
---

# Description

## Problem
Error paths are checked ad hoc with `contains` on stderr; only ~42 stdout-empty asserts across `_cli` files; no sweep that `--json` puts the envelope on stdout with empty stderr and the same exit code. Untested through the binary: malformed JSON on `task <ID> update` (exit 1 `patch is not valid JSON`), malformed JSONL on `question add`, malformed ids (`task notanid`), `move --top --bottom`. `ticket --json bogus` prints plain clap text on stderr (exit 2) — unpinned. Change summaries asserted with `contains` (`task_cli.rs:279-282`) pass on extra/misordered lines.

Contract wrinkle: clap usage errors exit **2**, the same code as needs-attention (drift / unresolved sync). An agent can't tell a typo from drift. See the question on this ticket.

## Fix
`tests/cli_errors.rs` with rows `(args, stdin, exit, stdout_empty, stderr_substr, json_error_code)`, each run in markdown and `--json` mode, asserting also "nothing written" (DB revision unchanged). Collapse `task_cli.rs:306-351`, `links_cli` / `theme_cli` error matrices, `cli_exec.rs:230-251` into it. Exact-line asserts for change summaries. Depends on the shared CLI harness.

## Acceptance
- Matrix covers every subcommand at least once with a usage error and a domain error.
- Every row verifies `--json` envelope shape on stdout, empty stderr, identical exit code.
- Exit-2 behavior for usage errors pinned per the decision.
