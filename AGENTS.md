<!-- ticket:skill:begin (v6) -->
## Ticket — task tracker

This project uses `ticket` (CLI). Track work there, not in chat:
`ticket task <ID>` to read · `ticket task new <title>` to create ·
`ticket task <ID> update` (stdin JSON) to change · ask humans via
`ticket task <ID> question add` (a markdown heredoc on stdin; `question
template` shows the form). Markdown by default, `--json` if you must parse.
Full help: `ticket --help` and every subcommand.
People also comment on this project's documents: `ticket doc comment list`.
Your writes are recorded as `agent:<name> for <your human>`: set
`TICKET_AGENT=<name>` if you are not detected or share a checkout.
<!-- ticket:skill:end -->

# Working in this repo

`ticket` is a single-binary Rust task tracker: an SQLite database per
project, a git-friendly markdown mirror in `docs/tasks/`, and a Svelte web UI
embedded in the binary.

Read before any non-trivial change:
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): module map, key flows, invariants, test layout. **Start here.**
- [docs/SPEC.md](docs/SPEC.md): the behavioral contract (§4 data model, §5 storage and mirror, §6 CLI, §7 server, §10 concurrency).
- [docs/CONVENTIONS.md](docs/CONVENTIONS.md): engineering rules and every gotcha found so far.
- [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md): dev world, SPA loop, gates. [docs/build.md](docs/build.md): SPA build, embedding, CI.
- `docs/adr/`: decisions of record. `CHANGELOG.md`: what changed.
- History only, not reference: `docs/HISTORY.md`, `docs/plan/`, `docs/history/`, `research/`.

Open work and human decisions live in the tracker (`ticket list`,
`ticket task <ID>`, `ticket task <ID> question …`), not in docs or chat.

## Never touch real data

- **The repo root is the live dogfood project.** `.ticket/` and `docs/tasks/`
  hold real tickets. Only change them through `ticket` commands on tickets
  you are working on; never from tests or probes.
- **Run anything else in a hermetic world.** Export these before the first
  binary call, or the cwd walk-up finds the dogfood project:
  `HOME=<tmp>/home TICKET_REGISTRY=<tmp>/registry TICKET_EMBED_MODELS_DIR=<tmp>/models`,
  then `mkdir -p "$HOME"`. Never touch the real `~/.config/ticket/` or
  `~/.cache/ticket/`, and never register test projects in the real registry.
- **Probe interactively in the dev world.** `just dev` serves a seeded fake
  project, KITE, from `target/dev-world/` on :7878 (`/KITE` in the browser).
  `eval "$(just dev-env)"` gives a shell inside it; `just dev-reset` wipes it.
- **Binary versions:** use the installed `ticket` on the dogfood project,
  never `target/debug/ticket`. Opening a database migrates it, even for a
  read; a debug build refuses to migrate its own checkout's
  (`TICKET_DEV_MIGRATE=1` lets it). After a schema change lands, `just install`.

## Frozen contracts

- **CLI tree, help text and markdown output** (SPEC §6, golden files). Any
  change moves the goldens and `MD_FMT_VERSION` in the same diff
  (`scripts/check-goldens.sh` enforces it).
- **Exit codes:** 0 ok · 1 error (usage errors included) · 2 needs attention
  (drift, unresolved sync, unadopted backlog).
- **SQLite migrations are append-only.** Bump `STORAGE_SCHEMA_VERSION` in
  `crates/ticket/src/consts.rs`. All SQL lives in `crates/ticket/src/store/`;
  raw SQL writes elsewhere silently skip the FTS index.
- **`discussion.jsonl` events** are versioned per line (`LOG_VERSION`). Never
  rewrite an existing line: its `v` is part of its eid.
- **SPEC.md changes** bump the SPEC version and add a CHANGELOG line in the
  same commit.

## Engineering rules

- No `unwrap`/`expect` on CLI paths; errors flow through `TicketError`.
- A failing command writes nothing (SPEC §10).
- Toolchain floor is current stable (`rust-version` in Cargo.toml);
  dependency pins must respect it.
- `crates/ticket/spa/dist/` is a gitignored build artifact (`just spa`).
  Pure-cargo builds serve a placeholder page; release and CI build the SPA
  first (`TICKET_REQUIRE_SPA=1`). Builds are byte-deterministic, and initial
  JS stays ≤ 300 KB gzip. Release embeds the dist; debug reads it from disk.
- Keep disk lean: no `cargo clean` once `target/` is ~10 GB.

## Build and verify

```sh
export PATH="$HOME/.cargo/bin:$PATH"               # cargo isn't on the non-interactive PATH
source ~/.nvm/nvm.sh && nvm use default --silent   # node via nvm (SPA work)
just check                         # SPA gates, then tests, clippy, fmt, goldens
cargo test --features embeddings   # feature-on leg
cargo test --release --test perf perf_ -- --ignored --test-threads=1   # perf budgets; serial is load-bearing
just e2e                           # Playwright against its own seeded world
just e2e-release                   # Playwright against the release binary's embedded SPA
scripts/e2e-loop.sh target/debug/ticket <tmp-dir>   # two-clone CLI loop
```

- Tests are split into targets: `crates/ticket/tests/{engine,cli,server,contract,crash}`
  plus `perf.rs`. Run one area with `cargo test --test <target> <area>::`.
- Never run two cargo commands at once: they overwrite the shared
  `target/debug/ticket`.

## Definition of done

- `just check` green.
- `cargo test --features embeddings` green.
- The perf leg green when you touch hot paths, `tests/common/` or `perf.rs`.
- `just e2e` green when you touch the SPA (`just e2e-release` too for build or embedding changes).
- `scripts/e2e-loop.sh` green when you touch sync or mirror behavior.
- One commit per ticket: `feat(TCK-xxxx): <title>` (or `fix(…)`).
