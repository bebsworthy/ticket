# Development

Working on `ticket` itself. Read [ARCHITECTURE.md](ARCHITECTURE.md) for the
system map and [CONVENTIONS.md](CONVENTIONS.md) for the rules and gotchas.
How the SPA gets into the binary and what CI runs: [build.md](build.md).

## Setup

```sh
export PATH="$HOME/.cargo/bin:$PATH"               # cargo is not on the non-interactive PATH
source ~/.nvm/nvm.sh && nvm use default --silent   # node via nvm — SPA work only
```

Rust: current stable (the `rust-version` in `Cargo.toml`). Node 24: for
the web UI. `crates/ticket/spa/dist/` is a gitignored build artifact, so a
fresh clone needs `just spa` before `just dev` shows the UI (`just dev`
runs it once, via `spa-ensure`, when the dist is missing). Without it,
`cargo build` still works and `ticket serve` shows a placeholder page.

## The repo root is live data

The repository dogfoods itself: `.ticket/` and `docs/tasks/` are the real
`TCK` project. Use the `ticket` CLI to track work there, but never run
tests, probes or experimental mutations against it, and never register test
projects in the real registry (`~/.config/ticket/projects.toml`).

## The hermetic dev world

```sh
just dev                     # build, seed target/dev-world/, serve KITE on :7878
eval "$(just dev-env)"       # this shell now lives in the world (HOME, registry,
                             #  models dir, PATH → target/debug/ticket, cwd = kite/)
just dev-reset               # delete the world; the next `just dev` re-seeds it
```

The dev-env shell keeps cargo/rustup, nvm, Playwright's browsers and the npm
cache pointed at the real installs (`RUSTUP_HOME`, `CARGO_HOME`, `NVM_DIR`,
`PLAYWRIGHT_BROWSERS_PATH`, `npm_config_cache`), so `cargo build`, `just e2e`
and `just check` work there; `git config user.name` is unset in the world's
HOME, so the actor is null unless `TICKET_ACTOR` is set.

`scripts/dev-world.sh` builds the world: its own `HOME`, registry and
models dir under `target/dev-world/`, and one seeded project, `KITE`, with
themes, tickets in several statuses, a parent ticket with children,
`blocks` and `related` links, and an open question. Open `http://127.0.0.1:7878/KITE`. The real
`~/.config/ticket`, `~/.cache/ticket` and the dogfood project are never
touched. `just dev 7890` picks another port.

For a one-off script outside the dev world, export **before the first
binary invocation**:

```sh
export HOME=<tmp>/home TICKET_REGISTRY=<tmp>/registry TICKET_EMBED_MODELS_DIR=<tmp>/models
mkdir -p "$HOME"
cd <tmp>                     # never inside the repo
```

## SPA loop

- `just spa` rebuilds `crates/ticket/spa/dist/`. A debug binary reads dist
  from disk, so refresh the browser; no Rust rebuild needed.
- `npm run dev` in `spa/` runs Vite with hot reload and proxies `/api` to
  `127.0.0.1:7878` — run `just dev` alongside it.
- The dist is gitignored: nothing to commit after a rebuild.

## Gates

```sh
just check                                   # cargo test · clippy · fmt · goldens · SPA gates
cargo test --features embeddings             # the feature-on leg
cargo test --release perf_ -- --ignored --test-threads=1   # perf budgets — serial is required
just e2e                                     # Playwright, against its own hermetic world
just e2e-release                             # Playwright on a --release binary serving the EMBEDDED SPA
scripts/e2e-loop.sh <ticket-binary> <workdir>   # agent loop, comments, claims, plan, search, purge, two-clone sync
```

`just check-spa` alone runs `npm ci`, `npm run check` (tsc + svelte-check,
warnings fail), `npm test` (vitest), the build and the bundle budget.
`just e2e` rebuilds the SPA and the binary, then runs Playwright; its
config seeds a temp world and serves it on port 7879 (`just e2e
smoke.spec.ts` runs one spec). `just e2e-release` builds `--release` and
runs smoke + journey + `embedded.spec.ts` with `TICKET_E2E_BIN` pointing at
it and `TICKET_E2E_EMBEDDED=1` (no `TICKET_SPA_DIR`), the path users get;
CI's `spa-release` job also moves the dist away so only the embed can serve.

The integration tests are six targets (`engine`, `cli`, `server`,
`contract`, `crash`, `perf`; ARCHITECTURE §6), each with a module per
area, so `cargo test --test <target> <area>::` runs one area:
`cargo test --test engine sync::` (every sync suite), `cargo test --test
engine store::tickets::` (one file), `cargo test --test cli task::` (the
`task` command spawned), `cargo test --test server sse::dedupe::` (one SSE
area), `cargo test --test server api::tasks::` (the task routes),
`cargo test --test contract render_golden::`, `cargo test --test crash`.
Plain `cargo test <name>` still matches any substring across targets.
SSE latency and shutdown budgets are perf tests (`perf_sse_*`); the correctness tests only wait (up to 10 s) for frames
they expect and prove silence with the sentinel barrier
(`common::sse::assert_quiet`), so they hold under load.

**Definition of done:** `just check` green; `cargo test --features
embeddings` green; the perf leg when touching hot paths; `just e2e` when
touching the SPA; `scripts/e2e-loop.sh` when touching sync or the mirror.

## Fuzzing

Four cargo-fuzz targets live in `fuzz/` (`parse_ticket_md`,
`frontmatter_yaml`, `fold_status_history`, `merge_ticket_md`). The crate is
nightly-only and excluded from the workspace; `fuzz/Cargo.lock` is
committed. CI (`.github/workflows/fuzz.yml`, pinned nightly) builds them on
every PR or push that touches `fuzz/`, `crates/ticket/src/` or `Cargo.lock`,
and runs each for 60 s every Monday (and on manual dispatch).

Setup, once: `rustup toolchain install nightly` and `cargo install
cargo-fuzz`.

```sh
just fuzz-build                 # build every target
just fuzz parse_ticket_md 60    # run one target for 60 s
```

`just fuzz` reads `fuzz/corpus/<target>/` (gitignored, libFuzzer's
writable corpus) and `fuzz/seeds/<target>/` (committed, small, taken from
the dev world's fake KITE mirror plus hand-made edge cases; `merge_ticket_md`
seeds are base/ours/theirs joined by `0xFF`). libFuzzer writes only to the
first directory, so the seeds stay untouched.

**A crash becomes a regression file:** libFuzzer saves the input under
`fuzz/artifacts/<target>/crash-…` (CI uploads it as a run artifact).
Minimize it with `cd fuzz && cargo +nightly fuzz tmin <target>
artifacts/<target>/crash-…`, then commit the minimized file under
`fuzz/regressions/<target>/` along with the fix. `cargo test --test
engine fuzz::` (`fuzz_regressions_replay`) replays every regression and seed
file through a stable mirror of its target's property, so the crash stays
fixed without nightly. When you change a target's body, change its arm in
`fuzz_target_property` (`crates/ticket/tests/engine/fuzz.rs`) too.

The same file is the stable property harness: one `#[test]` per parser
(no panic, classified errors, render→parse round trips), each with a
fixed seed. `TICKET_FUZZ_ITERS` sets the per-property budget (default
100 000; a soak: `TICKET_FUZZ_ITERS=1000000 cargo test --release --test
engine fuzz::`). The private parsers carry in-crate `fuzz_props` modules
(`cargo test --lib fuzz_props`).

## Contracts you can break by accident

- **CLI tree, help text, markdown output** are frozen (SPEC §6, golden files
  in `crates/ticket/tests/golden/`). A golden change needs a
  `MD_FMT_VERSION` bump in the same diff; `scripts/check-goldens.sh`
  enforces it. The frozen help cites SPEC section numbers, so SPEC keeps its
  numbering.
- **Schema:** append-only migrations in `store/schema.rs`; bump
  `STORAGE_SCHEMA_VERSION`.
- **SPEC changes** ride with a CHANGELOG line in the same commit.
- **SPA build** is byte-deterministic (CI builds twice and diffs); release
  builds set `TICKET_REQUIRE_SPA=1` so the placeholder is never embedded.

## Other recipes

| Recipe | Does |
|---|---|
| `just build` | SPA build, then `cargo build --all-targets` |
| `just install` | `build`, then `cargo install --path crates/ticket --locked --force --features embeddings` |
| `just test` / `clippy` / `fmt` / `check-goldens` | the individual gates |
| `just fuzz-build` / `just fuzz <target> [secs]` | cargo-fuzz build / run (nightly; see Fuzzing) |

`scripts/seed-history-from-git.py` is a one-off tool: it writes a
`history.log` for tickets that have none, rebuilt from the git history of
their `ticket.md`.
