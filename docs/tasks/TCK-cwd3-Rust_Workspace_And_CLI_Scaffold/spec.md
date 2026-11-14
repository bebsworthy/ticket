# Spec — Rust workspace and CLI scaffold

Reference: SPEC §2.1 (technology choices), §6 (CLI), §8 (exit-code hints).

## Layout

```
ticket/
  Cargo.toml            # workspace: crates/ticket
  crates/ticket/
    src/main.rs         # entry: parse → dispatch → envelope → exit code
    src/cli/mod.rs      # clap derive tree mirroring SPEC §6 exactly
    src/error.rs        # TicketError { kind, message, details }
    src/envelope.rs     # markdown/json dual rendering of results
    src/tty.rs          # is_terminal() helpers (std::io::IsTerminal)
    src/model/          # typed entities (ticket, comment, question, …)
    src/store/          # SQLite layer (TCK-gkaq)
    src/render/         # markdown output contract (TCK-4ab4)
    src/mirror/         # projection writer (TCK-k05c)
    src/sync/           # drift/import/conflict (TCK-px0y/0017/0018)
    src/server/         # axum + SPA (M3)
    src/skill/          # TCK-9864s
```

Dependencies (initial): `clap` (derive), `serde`, `serde_json`, `toml`, `sha2`,
`anyhow` (internal only — public errors go through `TicketError`), `tracing` +
`tracing-subscriber` (active only with `RUST_LOG`). Later tickets add `rusqlite`,
`serde_yaml`, `axum`, etc.

## Command tree

Implement with clap derive, three levels max (`ticket task <ID> question add`).
Every command carries doc-comment help derived from SPEC §6 wording; help text is
part of the agent-facing contract — review wording once, then freeze.

Global flags live on the root command and are threaded via `CliContext`:
`json: bool`, `project: Option<String>`, plus resolved-on-demand project info.

## Envelope and errors

- Markdown mode: human/agent markdown (contract formalized in TCK-4ab4).
- `--json`: `{"ok":true,"data":…}` or `{"ok":false,"error":{"code","message","details"}}`.
- Exit codes: `0` success · `1` operational error · `2` "needs attention"
  (drift detected, skill not installed, sync conflicts remain — SPEC §5.2.1/§8).
- `TicketError::kind` maps 1:1 to error codes: `NotFound`, `Conflict`, `Invalid`,
  `Storage`, `Io`, ` NotImplemented`.

## Stubs

Unimplemented commands return `Err(NotImplemented)` → exit 1 with
`not-implemented: this command lands in <ticket-id>` (map each stub to its ticket,
so agents understand the state of an M1-era binary).

## Tests

- Clap tree snapshot test: assert every command/flag from SPEC §6 parses.
- Envelope round-trip: success + each error kind → exact JSON + exit code.
- `version` prints semver + storage schema version + markdown-format version.
