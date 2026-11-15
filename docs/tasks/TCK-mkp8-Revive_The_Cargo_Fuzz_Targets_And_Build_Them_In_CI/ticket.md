---
id: TCK-mkp8

title: Revive the cargo-fuzz targets and build them in CI

status: done
closed: 2026-11-15T12:01:26Z
status_changed: 2026-11-15T12:01:26Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: [TCK-w7ea]

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified 2026-11-15)

- `fuzz/fuzz_targets/frontmatter_yaml.rs:1` reads `#![no_main();`. A stable `cargo check --bins` on a scratch copy of `fuzz/` fails only there ("unclosed delimiter"). With that one line fixed, all five targets (`parse_ticket_md`, `parse_spec_md`, `frontmatter_yaml`, `fold_status_history`, `merge_ticket_md`) type-check against today's library API. So the rot is one character, but nothing would have caught it.
- Root `Cargo.toml:6` has `exclude = ["fuzz"]`. No job in `.github/workflows/ci.yml` or `audit.yml` and no justfile recipe builds `fuzz/`. The comment at `fuzz/Cargo.toml:13-25` says the targets are "READY but not built in CI".
- `.gitignore:18-20` ignores `fuzz/corpus/`, `fuzz/artifacts/` and `fuzz/target/`. No seed or regression inputs are committed, and there is no `fuzz/Cargo.lock`.
- `parse_spec_md.rs` only fuzzes the UTF-8 check, which `tests/fuzz_parsers.rs:391` already covers on every iteration.
- **Local toolchain:** `cargo-fuzz` is **not installed** (`cargo fuzz` reports "no such command"). Before this probe there was no nightly toolchain either; only `stable` and `1.95.0` were listed. Note: running `cargo +nightly --version` during the probe made rustup **auto-install** `nightly-aarch64-apple-darwin` (1.102.0-nightly, 2026-11-13). It is still installed. Uninstalling it was refused by the sandbox, so the owner may want to run `rustup toolchain uninstall nightly`. Local `cargo fuzz build` still needs `cargo install cargo-fuzz`, which is the human's call.

## Scope

**In:** fix the target; drop `parse_spec_md`; add a fuzz CI workflow (build gate plus scheduled run); add just recipes; commit seed and regression dirs; replay the regressions in the stable harness; commit `fuzz/Cargo.lock`; update docs.
**Out:** new targets and new properties (TCK-w7ea); OSS-Fuzz or ClusterFuzzLite.

## Design

1. `frontmatter_yaml.rs:1` → `#![no_main]`.
2. Delete `fuzz_targets/parse_spec_md.rs` and its `[[bin]]`. Rewrite the stale header comment in `fuzz/Cargo.toml` to describe the new workflow.
3. Commit `fuzz/Cargo.lock` so the nightly builds are reproducible.
4. Add `fuzz/seeds/<target>/` (committed, small, ≤ ~30 files per target). There are no `ticket.md` fixtures under `tests/golden/`; those are CLI-output goldens, so the draft's "seed from goldens" does not apply. Take the seeds from the seeded dev world's KITE mirror (`scripts/dev-world.sh` → `target/dev-world/…/docs/tasks/*/ticket.md`, `history.log`, `spec.md`), which is fake data, never the dogfood `docs/tasks/`. Add a few hand-made edge cases (legacy `history:` block, `was:`, `parent:`, CRLF). For `merge_ticket_md`, the seeds are triples joined by 0xFF. `fuzz/corpus/` stays gitignored and is the writable corpus. libFuzzer takes several corpus dirs and writes only to the first: `cargo fuzz run T fuzz/corpus/T fuzz/seeds/T`.
5. Add `fuzz/regressions/<target>/` (committed, starts empty with a `.gitkeep`). Any crash found later gets minimized (`cargo fuzz tmin`) and committed here.
6. In `tests/fuzz_parsers.rs`, add a test `fuzz_regressions_replay` that walks `fuzz/regressions/*/*` (path via `env!("CARGO_MANIFEST_DIR")/../../fuzz/regressions`) and feeds each file to the matching target's property. It is a no-op while the dirs are empty. If TCK-q9f7 has landed, it goes in `tests/fuzz/` instead.
7. Add a new workflow `.github/workflows/fuzz.yml`, separate because `ci.yml` has no `schedule` trigger:
   - `build` job on `pull_request` and on `push: main`, using `paths:` filters for `fuzz/**`, `crates/ticket/src/**` and `Cargo.lock`. It uses `dtolnay/rust-toolchain@nightly`, `Swatinem/rust-cache@v2` and `cargo install cargo-fuzz --locked` (cached), then runs `cargo fuzz build` from `fuzz/`.
   - `run` job on `schedule` (weekly, Mon 04:00 UTC) and `workflow_dispatch`. It uses a matrix over the 4 targets and runs `cargo fuzz run $T fuzz/corpus/$T fuzz/seeds/$T -- -max_total_time=60`. On failure it uploads `fuzz/artifacts/$T/` with `actions/upload-artifact@v4`.
8. Add justfile recipes:
   - `fuzz-build`: `cd fuzz && cargo +nightly fuzz build`.
   - `fuzz target secs="60"`: `cd fuzz && mkdir -p corpus/{{target}} && cargo +nightly fuzz run {{target}} corpus/{{target}} seeds/{{target}} -- -max_total_time={{secs}}`.
9. Docs: update the fuzz row of ARCHITECTURE §6 (4 targets, `just fuzz`, weekly CI). Add a short "Fuzzing" section to DEVELOPMENT.md covering setup (`rustup toolchain install nightly`, `cargo install cargo-fuzz`), running, and how to turn a crash into a regression file. Rewrite the module doc of `tests/fuzz_parsers.rs:1-6`, which still says "no nightly toolchain".

## Contract impact

New CI yaml (`fuzz.yml`) and justfile recipes. There is no CLI, golden or `MD_FMT_VERSION` change, and no SPEC change, so no CHANGELOG line is required. Add one under "internal" anyway if the changelog has such a section.

## Acceptance criteria

- `cargo +nightly fuzz build` succeeds for all 4 remaining targets, locally (once cargo-fuzz is installed) and in the `fuzz.yml` build job.
- Reintroducing a syntax error in any target makes the `build` job red. Prove this once on a throwaway branch.
- A `workflow_dispatch` run of the `run` job is green for 60 s on every target, and a crash produces an uploaded artifact.
- `fuzz/seeds/<t>/` is non-empty for each target. `cargo test --test fuzz_parsers` runs the regression replay, and a file dropped into `fuzz/regressions/parse_ticket_md/` is exercised.
- `just fuzz parse_ticket_md 10` works locally.

## Gates

`just check` (includes clippy on `fuzz_parsers.rs`), `cargo test --features embeddings`, and `cargo +nightly fuzz build` locally if possible.

## Risks / open points

- CI cost: a nightly ASan build of the whole `ticket` lib takes several minutes. The `paths:` filter and rust-cache keep it off docs-only PRs. Question filed on the cadence; the default is weekly run plus build on relevant PRs and pushes.
- Nightly breakage can redden the build job for reasons outside our code. Mitigation: pin `nightly-YYYY-MM-DD` in `fuzz.yml` and bump it deliberately.
- TCK-w7ea builds on this (new targets, harness rework). This ticket only provides the plumbing and the regression replay hook.
