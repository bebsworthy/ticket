---
id: TCK-0031
title: v1 hardening
status: done
theme: quality
release: 4
created: 2026-08-24T18:00:00Z
modified: 2026-08-26T21:56:46Z
closed: 2026-08-26T21:56:46Z
status_changed: 2026-08-26T21:56:46Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-26T21:56:46Z
revision: 011648e2846e3601
blocks: []
related: []
parent:
---

# Description

The closing pass before calling it v1: crash-recovery proofs, e2e CLI suite,
parser fuzzing, performance budgets, docs completeness (README, skill sync,
build docs), and a release-checklist dry run. Nothing new ships here — this
ticket makes the existing surface trustworthy and keeps it that way.

## Scope

- Crash-recovery: kill-point tests (DB commit vs mirror write vs mirror_state
  update) proving `ticket sync` always heals to consistency.
- E2E: the concept's full agent loop scripted against a real project dir.
- Fuzz: `ticket.md`/`spec.md` import parsers + frontmatter YAML edge cases.
- Perf budgets: show/list/search timings on a 10k-ticket fixture, asserted in
  CI (generous ceilings, regressions caught not tuned).
- Docs: README quickstart, `docs/build.md` (SPA↔binary choreography), skill
  drift check, changelog hygiene; `cargo dist` config prepared but unpublished
  (distribution postponed, Q-031).

## Acceptance

- Every kill-point scenario ends in a state `ticket sync` reports clean (exit 0)
  with zero data loss (DB content survives; hand-edits either imported or in
  lost+found — never silently destroyed).
- The e2e loop test (init → create → spec → question → answer → resolve →
  close → sync) runs green in CI on macOS + Linux.
- Fuzzers run clean for 10⁶ iterations on both parsers (no panics; conflicts
  are valid outcomes, hangs are not).
- Perf: `show` <50 ms, `list` <100 ms, `search` <150 ms on 10k tickets (CI
  fixture, ±3× tolerance for runner noise).
