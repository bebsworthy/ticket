# Conventions — Accumulated Process Knowledge

Curated at milestone gates; appended by agents via journals. **Every implementer
reads this file first and follows it; every discovered convention or gotcha lands
here (through the journal + reviewer curation), never in someone's memory.**

## Repository

- Repo `/Users/boyd/wip/ticket`, branch `main`. One commit per ticket:
  `feat(TCK-NNNN): <title>` including plan-state files. WIP commits only per
  AUTONOMOUS-PLAN §3 P6. Never rewrite history.
- Layout (from TCK-0001 spec — update here if it evolves):
  `crates/ticket/src/{cli,store,model,render,mirror,sync,server,skill,embed}`.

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

(none yet — milestone reviewers move journal discoveries into this section)
