# TCK-0046 — drop the 1.85 MSRV floor

## Decision (user, 2026-08-27)

No interest in compatibility down to 1.85. The toolchain floor becomes
the dev stable itself: `rust-version = "1.95"` (kept, not deleted, so
cargo's resolver still picks dependency versions the floor can build).

## Changes

- Workspace `rust-version` 1.85 → 1.95; cargo-dist
  `rust-toolchain-version` follows.
- CI: the "MSRV 1.85" job and the embeddings msrv-check step are
  deleted; the embeddings job is renamed (test / clippy).
- AGENTS.md / README / CONVENTIONS / ARCHITECTURE updated to the new
  policy; the MSRV test-table row is gone.
- fastembed stays `=5.7.0` as the re-probed known-good — the ort
  rust-version 1.88 blocker no longer applies, so the bump is
  UNBLOCKED but not done (ADR-0002 amended: lifting the pin still
  requires re-running the Run-1 determinism probes).

Explicitly out of scope: the rustfmt drift on the default toolchain
(48 pre-existing sites) — separate chore; and the fastembed bump
itself.

## Verification

cargo check green (manifest/lock unchanged by the floor bump); ci.yml
parses as YAML; no living 1.85 reference remains (grep across
md/toml/yml/sh/justfile; history docs and the ADR's dated amendment
excepted).
