# Journal — GATE-4 (v1 release review)

- Scope: M4 = TCK-0029..0031 complete; **all 31 backlog tickets done**. This is
  the final gate — the "can we call it v1" decision: milestone + whole-product
  coherence, every gate re-run at exact counts, the new-user release story walked
  end-to-end, release-artifact posture (version / dist / CI), the final
  deviations audit, and the ranked residual-risk list.
- Reviewer authority: read-only over the product tree — this gate's ONLY write
  is this journal. Product/doc fixes are REPORTED for the orchestrator with
  fix shapes (GATE-3 precedent, sharpened: the two fixes below are test/CI
  files, but the allowance here is journal-only).
- Exit: PASS → DONE (release-ready, plan §12); FAIL → micro fix cycle on the
  findings, then re-gate.

## Run 1 — gate reviewer (2026-08-27)

### A. v1 coherence + release readiness

**SPEC §11 vs what shipped — all four milestones real.** Cross-checked
journals ↔ CHANGELOG ↔ README ↔ tree, ticket by ticket: M1 (0001..0012: CLI,
storage, registry, CRUD, hashes, desc/spec, links, themes, contract, mirror,
drift, skill) ✓ · M2 (0013..0018 + cutover: comments/re-anchoring, questions,
FTS5, auto-import/adoption, conflict resolution) ✓ · M3 (0019..0028: serve,
JSON API, SSE, ADR spike + SPA foundation, kanban, editor, commenting UI,
Q&A panel, themes/links UI) ✓ · M4 (0029..0031: optional embeddings, similar,
v1 hardening) ✓. SPEC's postponed items stay postponed (Q-031: no marketplace,
no distribution — confirmed nothing publishes, below). Every §6-§8 promise
re-exercised live this gate (C). No overclaim found in README/CHANGELOG:
claims verified against behavior (quickstart command shapes, serve/SPA/API
sections, gates blurb, budget numbers).

**The release story, walked as a NEW user (hermetic, from a fresh clone):**
`git clone` → `cargo +1.85 build` — **53 s, zero node** (the committed dist
is what rust-embed consumes; verified) → `ticket init` → `skill install`
(non-TTY defaults, SKILL.md + AGENTS.md landed) → full CLI work (theme, tasks
with `--theme/--release`, desc/spec via stdin, links, anchored comment,
questions) → `ticket serve` (embedded SPA served from the clone binary +
`/api` live) → the human answers over the API → the agent reads via CLI →
resolve → `move done` → mirror verified → hand-edit auto-import → both-sides
conflict → `--keep-file` → title rename (`git mv` semantics) → clean sync →
search/list/show. Every step exit-code-asserted. Full narrative in C1.
`ticket version` self-reports `0.1.0 · storage schema 3 · markdown format 1`.

**Release artifacts posture.**
- *Version:* `0.1.0` consistently (workspace, package, `ticket version`, dist
  config). Defensible while distribution is postponed: no git tags exist, no
  artifacts published, and "v1" in README/CHANGELOG is milestone language
  (the four-milestone scope), not a semver claim. Decide 1.0.0-vs-0.x
  deliberately when Q-031 is un-postponed (F4).
- *cargo dist:* `[workspace.metadata.dist]` plan-only (`installers=[]`,
  `publish-jobs=[]`, `create-release=false`, `pr-run-mode="plan"`); the pinned
  0.32.0 installer URL resolves (302 → CDN); **no publish/upload/release step
  anywhere** — ci.yml is the only workflow file, grepped.
- *CI matrix re-scan (the F1 class, every command):* all cargo/npm command
  forms valid — clippy `-- -D warnings` ✓, MSRV `+1.85 check` ✓, embeddings
  leg's three commands ✓ (ran them all green locally), every npm script named
  in the spa job exists in package.json ✓, perf uses the corrected
  `-- --ignored` form ✓, dist job runs `cargo dist plan` only ✓. **Two new
  F1-class defects found anyway** (F1/F2 below) — the class was not extinct.
- *Docs:* README truthful for v1 (live-verified); docs/build.md coherent
  (choreography, determinism, the named stale-index seam, perf/dist legs);
  ADRs 0001/0002 accurate (0002's pins match `model.rs`); QUESTIONS.md
  correctly empty. ONE doc inaccuracy: the CHANGELOG's top heading still says
  "M3 complete" while sheltering the entire M4 block and the "All 31 tickets
  done — v1 feature-complete" line (F3).

### B. Full gates (re-run from scratch, exact counts)

1. `cargo test` — **690 passed / 0 failed** (58 result lines; matches
   TCK-0031's pin exactly).
2. `cargo clippy --all-targets -- -D warnings` — clean.
3. `cargo fmt --check` — clean.
4. `scripts/check-goldens.sh` — `no golden-file changes`.
5. `cargo +1.85 check --all-targets` — clean (MSRV).
6. `just check-spa` — npm ci ✓ · tsc strict ✓ · vitest **203/203** · build ✓
   · budget **77.5 KB gzip ≤ 300 KB** · dist rebuild **byte-identical**
   (0 git changes — determinism holds).
7. `cd spa && npx playwright test` — **36 passed / 3 FAILED**, deterministic
   on re-run of the spec in isolation → **F1 (BLOCKER)**, below. The 36
   passing include the full real-browser app suite; the 3 failures are all
   in `e2e/smoke.spec.ts` (the dogfood read-only smoke).
8. Feature-on leg — `cargo test --features embeddings` **720/0** · clippy
   feature-on clean · `+1.85 check` feature-on clean (all three exactly the
   TCK-0031 pins).
9. Perf leg — first run **5/6: `perf_show_under_budget` FAILED at 86.0 s**
   (ceiling 150 ms); idle re-run (exact CI command) **6/6**; serial
   `--test-threads=1` run **6/6** with **show 5.2 ms** · list 12.7 ms ·
   search 26.4 ms · sync clean-audit 2.39 s. Root-caused as intra-binary
   parallel contention (F2, MEDIUM): the budget tests share one fixture
   world with the two sibling 30k-file `sync --repair` tests running as
   parallel threads in the same test binary; ±3× cannot absorb ~16000×
   contention. Not a product regression — the budgets themselves reproduce
   at (better than) TCK-0031's numbers.
10. `scripts/e2e-loop.sh` (fresh temp world, real debug binary) — **PASS,
    15 steps, `E2E LOOP OK`** (init → CRUD → questions → serve+curl human
    side → CLI reads answers → resolve → done → auto-import → conflict →
    keep-file → golden tree).

### C. Whole-product spot probes (hermetic worlds)

**C1 — the full concept loop as a USER, one continuous story on the
fresh-clone MSRV binary (not the e2e script).** init (idempotency not
re-probed here — suite-pinned) → skill install → `theme add` → `task new`
with theme+release ×2 → desc/spec set (stdin, summary-line contract) →
`link add blocks` → anchored `comment add` → 2-question JSONL batch → spawn
`serve --port 0` → **embedded SPA served** (`<!doctype html>` from the clone
binary) + `/api/health` (versions) + `/api/tasks` (both rows) → human
**approves q-000001 + answers q-000002 over the API** (`ok:true`) → agent
`question list --status answered` sees both (JSON carries the answer text) →
resolve ×2 → `move done` (closed_at stamped) → **mirror verified**: 3 files,
`status: done`, `theme: gate-four`, `blocks: [GRW-0002]`, description bytes,
`closed:` stamp, `## Resolved` with both q-ids in questions.md → hand-edit
(`release: 1→7`) → `sync` auto-imports (`imported: 1 · release changed`),
file keeps its bytes → both-sides conflict via the TCK-0018 poison-hook
crash shape → `sync` exit 2 with `conflict: 1` + both resolve commands →
`--keep-file` imports, `conflicts: 0` → **title change renames the mirror
dir** (old dir gone, staged as a git rename) → final sync clean. Bonus
evidence for the "actionable errors" bar: my own two probe mistakes were
each caught with precisely-worded messages — an out-of-range anchor
(`char 19 is out of range on line 1 — that line has 17 chars (valid chars:
1..=18)`) and a wrong-case conflict path (`no current conflict matches … —
candidates: <the exact right path>`).

**C2 — the optional feature story.** Default binary: `cargo tree -e normal`
has **0** fastembed/ureq/ort nodes; `--help`/`-h` sha256 `0b395c5e…` =
TCK-0030's frozen baseline, `similar` absent from help; feature-off
`index status` / `similar` exit 1 with the byte-exact build-feature pointer
(fires before any resolution). Feature-on: the 720-test leg carries the
end-to-end evidence hermetically (fixture model through the identical
loader: build→status→mutate-one→rebuild bit-identical, seeded-vector
similar ranking, live-filter, NaN/Inf hardening, API twin). The production
pin was NOT downloaded in any probe (hermeticity rule honored; its download
path was verified by TCK-0029/0030's verifiers against the wire).

**C3 — dogfood, read-only.** Spawned `serve` on the repo project: GET-only.
`/api/health` → ok, **31 tickets**, schema 3; `GET /api/tasks?status=done`
→ **31 rows**; bare `GET /api/tasks` → **0 rows** (open-default — all 31
tickets are done; this exact fact is F1's root cause). Working tree
byte-clean before/after (only gitignored WAL/SHM touched by the sanctioned
open).

**C4 — residue sweep (the banked v2 list, sniff test).** Probed the three
scariest: (1) TCK-0031 F2 — `sync --keep-file` after the same run's
auto-import healed the file: exit 1 with the honest `no current conflict
matches … the project has no unresolved conflicts`, zero data loss, next
sync clean ✓ as banked. (2) TCK-0031 F4 — duplicate mirror dir
(byte-identical AND a mutated cousin): invisible to `sync` (deterministic
registered-dir preference), nothing overwritten, never-destroy holds ✓ as
banked. (3) The all-closed board state (new at v1): the Closed group
renders **all 31 cards** when expanded (collapsed=0/expanded=31, real
browser) — product fine; only the smoke spec's assumption broke (F1).
Remaining banked items (`?all=1`, CJK terminals, control-char wording,
loadSuggestions guard, referencer cap, same-tick net-zero, stale-index
seam, fastembed pin freeze) are documented display/telemetry/infra edges
with owning records — **none is a v1-blocking defect in disguise.**

### D. Final audit

- **Deviations table completeness** (5 random tickets + the M3 trio read in
  full): TCK-0007 (11/11 ACCEPT), TCK-0013 (7/7 + SPEC 0.3.3), TCK-0020
  (8 deviations, 7 ACCEPT + 1 REJECT→fixed), TCK-0024 (6/6), TCK-0027
  (9, with 6 REJECTED→diagnosed as the fix-cycle's F1) — every
  journal-settled deviation has its STATE row and the adjudications match
  verbatim. TCK-0029/0030/0031 rows match their journals incl. the
  incidents and UPHELD rulings. No orphan deviations, no missing rows.
- **Journals ↔ STATE ↔ CHANGELOG consistency:** test-count lineage exact
  (M1 39→358 · M2 400→562 · M3 592→665 · M4 670→690 default, 692→720
  feature-on · vitest 65→203 · Playwright 4→39-as-then-claimed); every
  verdict PASS with fix-cycle counts matching; commit structure = 31
  `feat(TCK-*)` + 3 `chore(GATE-*)` + 1 `chore(cutover)` + baseline — one
  commit per unit, no gaps. One temporal note (F5): TCK-0031's
  "Playwright 39/39" was true only while its own ticket was still open.
- **Quality bar ("perfectly tested and usable, no knife edge") — honest
  assessment:** the PRODUCT meets the bar. Across every probe this gate
  could mount — fresh-clone MSRV build, the full user loop, crash-window
  conflicts, the residue seams — zero product defects surfaced; errors are
  actionable to a degree this pipeline can be proud of (two of my own
  mistakes were corrected by the binary's own messages). The RESIDUE is in
  the release harness, not the release: the gate suite is red at the
  release commit (F1) and the newest CI leg is flaky by construction (F2).
  Ranked residual risks for a v1 user:
  1. *(low-medium, repo front door)* F1+F2 — the advertised gates fail for
     a fresh contributor at the release commit; erodes trust in "all green".
  2. *(low, documented)* single-user last-write-wins concurrency; no
     optimistic locking (banked v2) — fine for the stated single-user scope,
     crash safety proven by the kill-point matrix.
  3. *(low)* fastembed `=5.7.0` freeze (~1 year behind upstream; lift at
     MSRV ≥ 1.88) — feature-off default users unaffected.
  4. *(low, documented)* stale-index redeploy seam: ≤300 s 404 window after
     a redeploy (build.md names it; hard refresh heals).
  5. *(low, documented)* SSE aggregate fingerprints can't name rows;
     same-tick net-zero changes wait for the paused-only poll.
  6. *(info)* the F2/F4 sync seams probed in C4.

### Findings

- **F1 — BLOCKER (gate 7 red at HEAD; deterministic; test-side, ~5 lines +
  a CI seed step).** `npx playwright test` = **36/39**: the three
  `e2e/smoke.spec.ts` specs fail because the dogfood project now has **zero
  open tickets** (all 31 done — the permanent v1 state): `firstTask()`
  reads bare `/api/tasks` (open-default → 0 rows) and the board spec needs
  a rendered card (the Closed group is collapsed → 0 cards). The spec's
  "there's always an open ticket in flight" assumption died when the 31st
  ticket closed; no prior run ever exercised the all-closed state, and the
  CI spa job (no remote exists; it has never run) is **red-by-construction
  on ANY checkout** — a fresh clone's DB is empty until adopted. Fix shape
  (verified): `firstTask` falls back open→done (`?status=done` returns 31,
  C3); the board spec expands the Closed group (probe: 31 cards render);
  CI seeds the disposable workspace DB with `ticket sync` after
  `cargo build` (the adoption path) — or the specs skip when every status
  is empty. Re-run gates 6–7 after; nothing Rust-side moves.
- **F2 — MEDIUM (perf CI leg nondeterministic; one-line fix).** The perf
  tests share one OnceLock fixture world but execute as parallel threads:
  budget runs can overlap the two sibling 30k-file `sync --repair` tests.
  Reproduced: show 86.0 s vs the 150 ms ceiling (570×; the ±3× "runner
  noise" allowance cannot cover ~16000× contention). Idle 6/6; serial
  `-- --ignored --test-threads=1` = 6/6 with show **5.2 ms** — the serial
  form is the intended sequence semantics (materialize once, then budget).
  Fix: append `--test-threads=1` in ci.yml's perf job + the two
  docs/build.md mentions + the perf.rs doc line.
- **F3 — LOW (docs): CHANGELOG top heading stale.** "## Unreleased — M3
  complete (GATE-3 PASS, 2026-08-26)" shelters the whole M4 block and the
  "All 31 tickets done — v1 feature-complete" line. Rename at the GATE-4
  commit (e.g. "## Unreleased — v1 complete (GATE-4, 2026-08-27)").
- **F4 — INFO (decision on record, no action): version `0.1.0` vs "v1".**
  Coherent everywhere; nothing is tagged or published (Q-031). "v1" is
  milestone language. Choose the release semver deliberately when
  distribution is un-postponed.
- **F5 — INFO (CONVENTIONS candidate): the temporal-trap class.** A suite
  assumption about the dogfood's *in-flight* state (an open ticket exists)
  broke the moment the pipeline completed; CI never ran, so nothing caught
  it earlier. Lesson: specs over the dogfood must be state-agnostic (or CI
  must run once before the release gate).

### Verdict

**Verdict: FAIL** — blocked on exactly one item: **F1** (gate 7 is red at
the release commit; the §10 "full suite green" checklist cannot be
certified with a deterministic 36/39). Everything else is green at exact
counts, the product itself showed zero defects across every probe, and the
v1 coherence audit is clean.

**Release-readiness statement:** Ticket-v1 is *functionally* releasable
today — a new user's full story (clone → MSRV build with no node → init →
agent CLI work → human web review → optional embeddings) was walked
end-to-end from a fresh clone without a single product failure, all ten
gate families pass at their pinned counts except the browser smoke, and
the final audit found the record (journals ↔ STATE ↔ CHANGELOG ↔ tree)
mutually consistent with every deviation adjudicated. But a release cannot
be *certified* while its own advertised gate suite is red at the release
commit: the three failing smoke specs are a test-harness staleness with a
known, verified ~5-line fix (plus a CI seed step), and F2's one-line perf
serialization should land in the same micro cycle. Recommended path:
dispatch one fixer for F1+F2 (+F3's heading), re-run gates 6, 7, and 9,
and re-gate — everything in this journal says that gate returns PASS.

## Outcome — FAIL → fix cycle (2026-08-27)

- Verdict: **FAIL (one blocker)** — F1 (Playwright smoke 36/39, dogfood
  all-closed + CI empty-DB, test-side fix with verified shape); F2 MEDIUM
  (perf parallel-contention flake, `--test-threads=1` fix validated 6/6 at
  show 5.2 ms); F3 LOW (CHANGELOG heading); F4/F5 INFO.
- All other gates green at exact counts: 690/0 default · 720/0 feature-on ·
  clippy/fmt/goldens/MSRV clean both legs · vitest 203/203 · budget 77.5 KB
  · dist byte-deterministic · perf 6/6 (idle + serial) · e2e-loop 15/15 ·
  fresh-clone MSRV build 53 s node-free · full user-loop probe PASS.
- Re-gate contract: after the F1 fix lands, re-run `just check-spa` +
  `npx playwright test` (expect 39/39) — plus gate 9 if F2's flag lands;
  no Rust surface changes, so gates 1–5/8 stand.

## Run 2 — re-gate (2026-08-27)

**Verdict: PASS.** The F1+F2 fix cycle (uncommitted tree over HEAD
4d663aa: `spa/e2e/smoke.spec.ts`, `.github/workflows/ci.yml`,
`docs/build.md`) was independently verified: the diff is
strengthened-not-weakened, every red gate re-ran green at its exact
pinned count, the CI spa job was simulated end-to-end on a fresh
checkout and passed 39/39 in CI mode, and the adversarial state probes
found no new blocker. Two LOW residues (R1: the perf.rs doc-comment
line Run 1's F2 fix shape named was missed; F3: the CHANGELOG heading
rename, already scheduled for the GATE-4 commit) — neither touches a
gate. Run 1's release-readiness statement is CONFIRMED with the "red
gate suite" caveat now lifted.

### 1. The diff, checked (strengthened-not-weakened)

- `smoke.spec.ts`: **every original assertion retained verbatim.**
  Switcher spec and 409 spec are byte-identical. `firstTask` keeps the
  `expect(response.ok())` on bare `/api/tasks` and ADDS the same
  assertion for the `?status=done` fallback URL (strengthened). The
  board spec is purely additive: a NEW `openResponse.ok()` assertion
  plus the conditional Closed-group expansion; the original five
  assertions (board visible · cards ≥ 1 · columns ≥ 1 · deep-link click
  → detail · url contains `/t/`) all stand. The two-space
  `--keep-db  ` byte-pin is untouched.
- `ci.yml` seed step: positioned after `cargo build --bin ticket`, uses
  `target/debug/ticket` from the workspace root — correct. The
  register-before-sync reasoning checks out against the source:
  `/api/projects` (`server/api.rs::projects_list`) reads
  `Registry::load_default()` → `$HOME/.config/ticket/projects.toml`
  (empty on a fresh runner — hence `register`), while `sync` resolves
  the project by walking up from CWD to the committed
  `.ticket/config.toml` and adopts `docs/tasks` into the (gitignored,
  absent) DB. Verified empirically below.
- Perf flag: `-- --ignored --test-threads=1` — after the `--`, in the
  `run:` command (the step *name* also updated to "serial"); both
  `docs/build.md` command mentions + the smoke-list seed note carry the
  same content. ONE miss: `crates/ticket/tests/perf.rs:15` still says
  `cargo test --release perf_ -- --ignored` (R1 below).

### 2. Red gates re-run (all green, exact counts)

- **Gate 7** `cd spa && npx playwright test` (live dogfood): **39/39**
  (11.1 s). Smoke spec re-run in isolation 3×: 4/4 each — deterministic,
  no toggle flake.
- **Gate 6** `just check-spa`: full chain green — npm ci · tsc strict ·
  vitest **203/203** (16 files) · build ✓ · budget **77.5 KB gzip ≤
  300 KB** · dist rebuild **byte-identical** (git-clean after).
- **Gate 9** `cargo test --release perf_ -- --ignored
  --test-threads=1`: **6/6** (107.45 s; fixture materializes first,
  then budgets — the intended sequence). Measured: **show 5.72 ms**
  (budget 50 ms, ceiling 150 ms), consistent with Run 1's 5.2 ms.
- **Gate 1** `cargo test`: **690 passed / 0 failed** across 58 result
  lines — the exact pin. (No Rust surface changed, so gates 2–5/8
  stand per Run 1; nothing in the fix touches Rust.)

### 3. Adversarial probes

- **(a) FRESH-CHECKOUT CI SPA-JOB SIMULATION** (git archive HEAD →
  /tmp tree + the fixed spec overlaid; temp HOME; faithful step
  order): npm ci · tsc · vitest 203/203 · build (asset hash
  `index-PZSL6AS1.js` — byte-identical to the live repo's rebuild:
  cross-tree determinism) · budget OK · cold `cargo build` 16.8 s ·
  **seed**: `project register` exit 0 (registry at the temp HOME path),
  `sync` exit 0 with **31 adopted, conflicts 0 · missing 0 · extra 0 ·
  clean 31** · serve probes: `/api/health` 31 tickets schema 3,
  `/api/projects` → TCK/31 (proves the register requirement),
  `/api/tasks` → 0 rows (open-default), `?status=done` → 31 rows —
  exactly the permanent dogfood state the specs are now written for ·
  full suite `CI=true`: **39/39**. (Two probe artifacts en route — my
  browsers-path env plumbing and my own leftover server squatting the
  comments fixture's port 7891 — both self-inflicted, diagnosed, and
  clean on re-run; not product/fix defects. The `registry: none` serve
  banner is benign: it lists only OTHER projects, test-pinned in
  `server/mod.rs`.)
- **(b) state-agnosticism beyond all-done**: a 1-open-ticket project
  passes **4/4** — with one nuance: a bare `task new` ticket (empty
  description) fails the detail spec's `.md-render`-visible assertion,
  so the spec's real precondition is "≥1 ticket WITH a description",
  not merely "≥1 ticket". Every official shape satisfies it (live
  dogfood, CI-seeded mirror docs). An EMPTY project (seed step
  skipped): 3 specs fail with the explicit named error
  `no tasks in /api/tasks (open) or /api/tasks?status=done — cannot
  smoke`; the switcher spec still passes. Honest, named degradation —
  and unreachable in CI, which now seeds; immaterial.
- **(c) board-spec toggle leakage**: expansion persists at
  `ticket.spa.board.<code>.closedExpanded` in localStorage; Playwright
  gives every test a fresh context, so nothing leaks between tests or
  files (CI's model included). Stability: 2 full-suite runs + 3
  isolated smoke runs, zero flakes; CI additionally retries once.

### 4. Residual sniff

Bare `/api/tasks` appears in e2e ONLY inside the two fixed smoke-spec
sites; every other e2e file drives hermetic temp-project fixtures with
explicit states. No scripts/ or docs open-ticket assumptions. Remaining
residues: R1 and F3 (below) — plus the F4/F5 info items from Run 1,
unchanged.

### Findings (Run 2)

- **R1 — LOW (doc residue, one line): `crates/ticket/tests/perf.rs:15`
  doc-comment** still shows the command without `--test-threads=1`;
  Run 1's F2 fix shape explicitly named "the perf.rs doc line". All
  executable surfaces (ci.yml run-command, both build.md mentions) are
  correct. Fold into the GATE-4 commit.
- **F3 — LOW (unchanged, already scheduled): CHANGELOG top heading**
  still "M3 complete"; Run 1 scheduled the rename for the GATE-4
  commit itself. Not a gate.
- **INFO — the state-agnosticism boundary**: the smoke specs'
  precondition is "≥1 ticket with a description" (a bare empty-desc
  ticket fails the detail spec's md-render assertion). Worth a
  comment-line tweak if anyone ever points the smoke at a scratch
  project; all official shapes (dogfood, CI seed) satisfy it.

### Verdict

**Verdict: PASS.**

**Release-readiness statement (confirms Run 1's, caveat lifted):**
Ticket-v1 is releasable — a new user's full story (clone → MSRV build
with no node → init → agent CLI work → human web review → optional
embeddings) was walked end-to-end from a fresh clone without a single
product failure (Run 1 C1), all ten gate families now pass at their
pinned counts **including the browser smoke (39/39 both on the live
dogfood and on a simulated fresh CI checkout)**, perf is deterministic
serial 6/6 at show 5.72 ms, the default suite is 690/0, the dist is
byte-deterministic, and the record (journals ↔ STATE ↔ CHANGELOG ↔
tree) is mutually consistent. The one condition Run 1 withheld — "a
release cannot be certified while its own advertised gate suite is red
at the release commit" — is now met: the advertised gates are green at
the fixed tree. Land R1 + F3's heading in the GATE-4 commit and DONE
(plan §12): 31/31 tickets, v1 feature-complete.
