# Changelog

Format: one line per ticket, newest first. Dates are UTC. The spec's changelog
lives in `docs/SPEC.md`; this file tracks the product.

## Unreleased

- **TCK-0001 — Rust workspace and CLI scaffold.** Cargo workspace (`crates/ticket`,
  edition 2021, MSRV 1.85); complete SPEC §6 command tree as stubs with frozen help
  text (`not-implemented` errors name each landing ticket); global `--json` /
  `--project` (+ `TICKET_PROJECT`) flags; JSON envelope + 6-kind error model +
  0/1/2 exit codes; `ticket version` (semver, storage schema 0, markdown format 0);
  CI workflow + `justfile` gate runner; README with MSRV policy. 39 tests.
