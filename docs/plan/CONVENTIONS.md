# Conventions — Accumulated Process Knowledge

Curated at milestone gates; appended by agents via journals. **Every implementer
reads this file first and follows it; every discovered convention or gotcha lands
here (through the journal + reviewer curation), never in someone's memory.**

## Repository

- Repo `/Users/boyd/wip/ticket`, branch `main`. One commit per ticket:
  `feat(TCK-NNNN): <title>` including plan-state files. WIP commits only per
  AUTONOMOUS-PLAN §3 P6. Never rewrite history.
- Layout (from TCK-0001 spec, evolved through TCK-0003/0005 — update here if it
  evolves): `crates/ticket/src/{cli,task,project,hashes,clock,store,model,render,
  mirror,sync,server,skill,envelope,error,tty,consts}` (`hashes` added by TCK-0005
  as the single canonicalization/hashing source; `task`/`project`/`clock` by
  TCK-0003/0004).

## Rust

- Edition 2021; `clap` derive; errors flow through `TicketError`
  (`error.rs`): kinds `NotFound|Conflict|Invalid|Storage|Io|NotImplemented`.
- Exit codes: 0 ok · 1 operational error · 2 "needs attention"
  (drift, skill-not-installed, sync conflicts).
- JSON envelope: `{"ok":true,"data":…}` / `{"ok":false,"error":{code,message,details}}`.
- No `unwrap`/`expect`/panics on CLI paths (tests may). Indexing audited at review.
- Gates: `cargo test` · `cargo clippy -D warnings` · `cargo fmt --check` before
  every report; verifiers re-run all three.
- Timestamps: one helper `now_utc()` → `"%Y-%m-%dT%H:%M:%SZ"`; never ad-hoc.
- SQLite: all SQL lives in `src/store/`; migrations append-only; destructive
  DDL forbidden (SPEC §5.1).
- Newline/hash canonicalization is defined once in TCK-0005 and imported from
  there — no second implementation.

## Tests

- Tempdir projects for anything touching storage; no global state; suite is
  hermetic (no network — mock the one M4 download test locally).
- Golden files under `crates/ticket/tests/golden/` pin the markdown contract
  (TCK-0009); co-change with `MD_FMT_VERSION` is test-enforced.
- Parity harness (TCK-0020) and the e2e loop (TCK-0031) are load-bearing:
  any change that touches shared behavior must keep them green.

## Process

- Sub-agents: self-contained briefs (AUTONOMOUS-PLAN §4), double persistence
  (journal + final message), never commit, never touch STATE.md.
- Deviations logged in STATE `## Deviations`; SPEC.md changes ride in the same
  commit with a Changelog line.
- `docs/QUESTIONS.md` = human-decision inbox; interim choices marked as such.

## Discovered gotchas

(from TCK-0001 research, journal Run 1 — verified on this machine)

- `~/.cargo/bin` is **not** on non-interactive shell PATH — every brief/script
  must `export PATH="$HOME/.cargo/bin:$PATH"` before cargo gates.
- **Clippy gate form:** `cargo clippy -D warnings` fails on cargo 1.95 (`-D`
  rejected before `--`). The correct gate everywhere (justfile, CI, briefs):
  `cargo clippy --all-targets -- -D warnings`.
- `cargo new` defaults to `edition = "2024"` — the workspace must set
  `edition = "2021"` explicitly.
- **Commit `Cargo.lock`** (single-binary workspace): pinning clap exactly is
  what actually freezes `--help` output.
- Toolchain: rustup stable = 1.95.0 (clippy + rustfmt installed); MSRV policy
  = 1.85 (`rust-version` in Cargo.toml), raised only when a dependency bump
  requires it, recorded as a deviation.
- clap 4: global flags need `global = true` on the root; `task <ID> …` needs
  `external_subcommand` capture + two-stage re-parse (post-ID flags are
  swallowed otherwise); do NOT set `args_conflicts_with_subcommands`; keep
  `wrap_help` disabled for byte-stable help; clap exits **2** on unknown
  command/flag (overloads our "needs attention" 2 — documented, accepted).
- `tracing-subscriber` needs `default-features = false, features =
  ["env-filter", "fmt"]` (env-filter alone lacks `fmt()`); init via
  `EnvFilter::from_default_env()` → silent unless `RUST_LOG` set.
- No `rustfmt.toml` — `cargo fmt --check` is clean by default with edition 2021.
- Test hygiene: **zsh does not word-split unquoted `$var`** — probe loops must
  pass explicit argv (`ticket task $tokens` sends `"desc get"` as ONE token and
  can fake a parse result).
