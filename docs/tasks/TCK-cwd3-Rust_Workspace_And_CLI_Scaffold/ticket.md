---
id: TCK-cwd3
was: TCK-0001

title: Rust workspace and CLI scaffold

status: done
closed: 2026-08-24T17:29:17Z
status_changed: 2026-08-24T17:29:17Z

theme: core

release: 1

created: 2026-08-24T18:00:00Z

blocks: [TCK-gkaq]

related: []

parent:

rank:
---

# Description

Everything starts here: the cargo workspace, the clap command tree with full `--help`
for every (sub)command per SPEC §6, the `--json` / `--project` global flags, the JSON
output envelope, the error/exit-code contract, and the module layout the other tickets
build on. Commands are wired as stubs that print a "not implemented" error with the
right exit code, so the CLI surface is frozen early and agents get stable help text.

## Scope

- Cargo workspace, crate `ticket` (bin + lib), Rust edition 2021, MSRV policy.
- Full command tree as stubs: init, serve, project, task (all subcommands), list,
  search, similar, theme, sync, skill, version.
- Global flags: `--json`, `--project <code>` (+ `TICKET_PROJECT` env).
- JSON envelope + error model + exit codes; TTY detection helper.

## Acceptance

- `ticket --help` and every subcommand's `--help` render complete, spec-aligned help.
- `ticket version [--json]` works end-to-end (only non-stub command).
- Unknown command/flag → clap error, exit ≠ 0, clean message (no panic paths).
- `cargo clippy -D warnings` and `cargo fmt --check` clean in CI config.
