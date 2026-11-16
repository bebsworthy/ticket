<!-- ticket:skill:begin (v2) -->
## Ticket — task tracker

This project uses `ticket` (CLI). Track work there, not in chat:
`ticket task <ID>` to read · `ticket task new <title>` to create ·
`ticket task <ID> update` (stdin JSON) to change · ask humans via
`ticket task <ID> question add` (a markdown heredoc on stdin; `question
template` shows the form). Markdown by default, `--json` if you must parse.
Full help: `ticket --help` and every subcommand.
<!-- ticket:skill:end -->

# Working in this repo

`ticket` is a single-binary Rust task tracker (embedded SQLite per project,
git-friendly markdown mirror, web UI embedded in the binary). **Read
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before any non-trivial change** —
module map, key flows, frozen contracts, test layout. Behavioral spec:
[docs/SPEC.md](docs/SPEC.md). Conventions & gotchas:
[docs/CONVENTIONS.md](docs/CONVENTIONS.md). Dev workflow:
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Ground rules

- **The repo root is the live dogfood project**: `.ticket/` and `docs/tasks/`
  hold real data. Treat them as read-only in tests and probes; run anything
  that executes the binary in a hermetic temp world.
- **Probe interactively in the dev world**: `just dev` serves a hermetic
  world (`target/dev-world/`: own HOME + registry, seeded fake project
  KITE) on :7878 — `/KITE` in the SPA; `eval "$(just dev-env)"` puts a
  shell inside it for CLI pokes; `just dev-reset` wipes it. Never exercise
  mutations against the repo-root dogfood project or register test
  projects in the real registry.
- Hermetic wrapper — exports **before the first binary invocation** (cwd
  walk-up otherwise resolves the dogfood project): `HOME=<tmp>/home`,
  `TICKET_REGISTRY=<tmp>/registry`, `TICKET_EMBED_MODELS_DIR=<tmp>/models`,
  `mkdir -p "$HOME"`. Never touch the real `~/.config/ticket/` or
  `~/.cache/ticket/`.
- The CLI tree, help text, and markdown output are **frozen contracts**
  (SPEC §6, golden files). Changing them is a contract change: goldens and
  `MD_FMT_VERSION` must move in the same diff (`scripts/check-goldens.sh`
  enforces). Exit codes: 0 ok · 1 error · 2 needs-attention (drift,
  unresolved sync).
- SQLite migrations are **append-only**; bump `STORAGE_SCHEMA_VERSION`
  (`crates/ticket/src/consts.rs`). All SQL lives in `crates/ticket/src/store/`
  — raw SQL writes silently bypass the FTS index.
- `crates/ticket/spa/dist/` is a **gitignored build artifact** (`just spa`);
  pure-cargo builds serve a placeholder; release/CI build it first
  (`TICKET_REQUIRE_SPA=1`); byte-deterministic; initial-JS budget ≤ 300 KB
  gzip. Release embeds it, debug reads disk.
- No `unwrap`/`expect` on CLI paths; errors flow through `TicketError`.
  Toolchain floor is current stable (`rust-version` in Cargo.toml);
  dependency pins must respect it — no back-compat promise below it.
- Keep disk lean: no `cargo clean` once `target/` is ~10 GB.

## Build & verify

```sh
export PATH="$HOME/.cargo/bin:$PATH"               # cargo: not on non-interactive PATH
source ~/.nvm/nvm.sh && nvm use default --silent   # node via nvm (SPA work only)
cargo test                          # full default suite (hermetic)
just check                          # test + clippy + fmt + goldens + SPA gates
cargo test --features embeddings    # feature-on leg
cargo test --release perf_ -- --ignored --test-threads=1   # perf budgets — serial is load-bearing
just e2e                            # browser e2e (hermetic: serves its own seeded world)
```

## Where things are

- `docs/ARCHITECTURE.md` — system map, flows, invariants, testing layout (**start here**)
- `docs/SPEC.md` — behavioral contract (§4 data model, §5 storage/mirror, §6 CLI, §7 server, §10 concurrency)
- `docs/CONVENTIONS.md` — engineering rules + every discovered gotcha
- `docs/DEVELOPMENT.md` — dev world, SPA loop, gates · `docs/build.md` — SPA ↔ rust-embed ↔ CI
- `docs/adr/` — decisions of record · `CHANGELOG.md` — what changed
- Open work and human decisions: the tracker itself (`ticket list`, `ticket task <ID> question …`)
- History only (not reference): `docs/HISTORY.md`, `docs/plan/`, `docs/history/`, `research/`

## Definition of done

`just check` green (incl. SPA gates); `cargo test --features embeddings` green;
perf leg green when touching hot paths; Playwright green when touching the SPA; `scripts/e2e-loop.sh` green
when touching sync/mirror behavior. SPEC.md changes ride in the same commit
with a CHANGELOG line. Commit per ticket: `feat(TCK-xxxx): <title>`.
