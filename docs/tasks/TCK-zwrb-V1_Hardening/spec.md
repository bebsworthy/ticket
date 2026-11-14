# Spec — v1 hardening

Reference: SPEC §10 (integrity), §11 (M4), Q-031 (distribution postponed).

## Crash-recovery matrix (the core of this ticket)

Kill points (SIGKILL the CLI at each, via a test harness that pauses on an env
hook or uses fault-injection at store boundaries):

| Kill between… | Resulting state | Healed by |
|---|---|---|
| DB commit ↔ mirror file write | files stale vs DB | next write / `sync --repair` (hash mismatch w/ clean DB → regenerate) |
| mirror write ↔ mirror_state update | file newer than record | next audit sees drift w/ unchanged revision → import (no-op diff) → converge |
| counter increment ↔ ticket insert (rolled back) | counter gap | accepted by design (never reuse) |
| transaction begin ↔ commit (any op) | nothing applied | nothing to heal |
| file regen temp-write ↔ rename | old file intact | retry |
| lost+found write ↔ overwrite (`--keep-db`) | worst case: no backup yet, file overwritten | acceptable: `--keep-db` is explicit; document ordering (backup first, tested) |

Each row = one test asserting the heal path lands `ticket sync` exit 0 and
(where applicable) the file's pre-kill content is either applied or in
`.ticket/lost+found/`.

## E2E loop test

Script (shell driver, run in CI matrix macOS/Linux):

```
ticket init E2E --path tmp/proj --task-dir docs/tasks
ticket task new "Loop test" → capture ID
ticket task <ID> spec set < file
ticket task <ID> question add < jsonl
# human side (API against spawned serve):
approve suggestion; answer second question
ticket task <ID> question list --status answered
ticket task <ID> question resolve <qid>   (both)
ticket task <ID> move done
hand-edit ticket.md (description) → any CLI op → assert imported
both-sides edit → assert conflict → ticket sync --keep-file → clean
ticket sync → exit 0; tree compared against golden
```

Asserts exit codes, output markers (`changed:`, `imported:`, conflict strings),
and final file tree — the whole SPEC in one walk.

## Fuzzing

`cargo-fuzz` targets: `parse_ticket_md`, `parse_spec_md` (arbitrary bytes with
a frontmatter-shaped dictionary). Invariants: no panic, no hang (timeout
corpus entries), result ∈ {Ok, Err-with-position}. Seeds: every golden mirror
fixture + the fuzzer-found corpus committed to `corpus/`.

## Perf budgets

Fixture generator: 10k tickets (realistic text: lorem + duplicated real-spec
samples), comments/questions on 20%. Measure via `hyperfine`-style harness
inside `cargo test --ignored perf_*` (CI job, generous ±3× ceilings):
`show` 50 ms · `list` 100 ms · `search` 150 ms · `sync` (clean audit) 2 s.
Failures file an issue; the ticket's ceilings are guardrails, not tuning work.

## Docs & release prep

- `README.md`: what/why, install-from-source, 60-second quickstart (init →
  new → question loop), pointer to SPEC.
- `docs/build.md`: SPA build ↔ rust-embed ↔ CI choreography (TCK-pjvc/0023).
- Skill sync check extended: SKILL.md command list vs `--help` (TCK-9864s test)
  now also covers M2–M4 commands.
- `cargo dist` config committed, `--dry-run` in CI, **no publishing**
  (Q-031 postponed — the config rots visibly in CI instead of in someone's
  memory).
- CHANGELOG.md started (Keep a Changelog format; unreleased section).
