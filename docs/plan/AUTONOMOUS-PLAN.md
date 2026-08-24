# Ticket — Autonomous Implementation Method

- **Version:** 1.0 (2026-08-24)
- **Executor:** the ZCode main session acting **strictly as orchestrator** — it never
  authors product code, tests, or docs; it dispatches all substantive work to
  sub-agents, tracks state, and commits.
- **Scope:** implement backlog tickets **TCK-0001 → TCK-0031 in ID order** (ID order
  is a valid topological order of the `blocks:` DAG — all edges point forward),
  through the four milestone gates, to a fully tested, usable product.
- **Quality bar ("no knife edge"):** every ticket ships with its acceptance criteria
  independently verified with recorded evidence, the full regression suite green,
  clippy/fmt clean, actionable error messages, docs and CHANGELOG current. Nothing
  half-wired is ever committed to main as "done".

---

## 1. Files this method runs on

| File | Role | Written by |
|---|---|---|
| `docs/SPEC.md` | Product specification v0.3 — the design truth | sub-agents only via logged deviation (see §9) |
| `docs/tasks/TCK-*` | The backlog (mirror format; becomes live mirror at cutover, §8) | implementer within scope; status by orchestrator (§3 P5) |
| `docs/plan/AUTONOMOUS-PLAN.md` | This method — read at every session start | orchestrator only |
| `docs/plan/STATE.md` | **The single restart pointer**: current ticket, phase, counters, history, cutover/gate flags | orchestrator only, at every phase transition |
| `docs/plan/CONVENTIONS.md` | Accumulated process knowledge: conventions, gotchas, test patterns, decisions | curated by milestone-reviewer; appended by every agent via journal |
| `docs/plan/journal/TCK-NNNN.md` | Per-ticket execution journal (brief, runs, deviations, evidence, outcome) | every dispatched agent appends its report; created by orchestrator at P0 |

Everything is committed, so **git history + STATE.md + the current journal fully
reconstruct execution context after any interruption**.

## 2. Roles and dispatch rules

The orchestrator dispatches sub-agents (Agent tool, `general-purpose`) in five kinds:
**researcher**, **implementer**, **verifier**, **fixer**, **milestone-reviewer**.

Rules that apply to every dispatch:

1. **Briefs are self-contained.** Sub-agents start with zero context. Every brief
   carries: absolute paths, the ticket id, exactly which docs to read first, the
   task boundary, the completion contract, and the report format (§4).
2. **One ticket in flight.** Sequential execution; no parallel work packages
   (determinism and trackability beat speed here).
3. **Sub-agents never run `git commit`, `git push`, or any history mutation**; they
   never edit `docs/plan/STATE.md`; they append only to their assigned journal file.
4. **Double persistence:** every agent (a) appends its report to
   `docs/plan/journal/TCK-NNNN.md` and (b) returns the same report as its final
   message. Orchestrator context loss is then recoverable from disk alone.
5. **Orchestrator's only writes:** `docs/plan/*` (except journals), ticket frontmatter
   status (pre-cutover only, §8), `.gitignore`, git commands, and dispatch calls.
6. **Scope containment:** implementers touch what the ticket's `spec.md` covers plus
   the minimal seams it must integrate with. Anything beyond → deviation log, not
   silent creep.

## 3. Per-ticket pipeline

Phases advance strictly in order; STATE.md records the current phase.

### P0 — Brief assembly (orchestrator, no sub-agent)
Create `docs/plan/journal/TCK-NNNN.md` with header + pointer list. Read the ticket's
`spec.md` + `ticket.md` and the journals of its `blocks:` dependencies; note anything
a fresh implementer must know that is *not* in the spec (discoveries, conventions
added since). Compose the implementer brief from the template (§4). Decide whether a
research phase is needed (tickets flagged: **TCK-0001** toolchain/CI baseline,
**TCK-0019** rust-embed build choreography, **TCK-0022** is itself a spike,
**TCK-0029** embedding crate selection — plus any verifier-flagged uncertainty).

### P1 — Research (conditional, researcher agent)
Question-driven, timeboxed, output = short report in the journal with a
recommendation the implementer brief will cite. No code changes.

### P2 — Implementation (implementer agent)
Implements the ticket's `spec.md` exactly: code, unit/integration tests enumerated
in its *Tests* section, help texts, fixtures. Must run the full check suite
(Rust: `cargo test`, `cargo clippy -D warnings`, `cargo fmt --check`; SPA once it
exists: `npm run build` + its checks) before reporting. Reports: files touched,
tests added, suite results, deviations (§9), open risks. **Does not commit.**

### P3 — Verification (verifier agent — fresh, never the implementer's session)
Verifies the *working tree* (uncommitted state) against the ticket's `ticket.md`
**Acceptance section literally**, criterion by criterion, by running real commands
and capturing evidence; re-runs the full check suite; reviews `git diff` for scope
creep and knife edges (panics on CLI paths, unwrapped errors, dead flags, stale
help, untested edge cases from the spec). Output: **PASS** or **FAIL** with a
numbered findings list, each finding carrying reproduction evidence.

### P4 — Fix loop (fixer agent, only on FAIL)
Dispatch a fixer with the findings + original brief + journal. It fixes and re-runs
the suite; then P3 re-verifies (fresh verifier again). **Max 3 fix cycles.** If still
failing: dispatch a researcher on the specific failure (root-cause redesign), then
max 2 more cycles. If still failing: mark ticket `BLOCKED` in STATE.md (halt the
pipeline — see §9), leave working tree clean via WIP commit, and surface to the
human. We halt rather than ship a knife edge.

### P5 — Bookkeeping (orchestrator)
1. Ticket status → `done`: pre-cutover, edit the frontmatter of
   `docs/tasks/TCK-NNNN-*/ticket.md`; post-cutover, use the real CLI
   (`ticket task TCK-NNNN update <<< '{"status":"done"}'`).
2. Append verdict + evidence pointer to the journal (from the verifier report).
3. Update STATE.md: history row, `current` → next ticket, phase → `P0`, reset
   attempt counters; append any new conventions the verifier surfaced into
   CONVENTIONS.md (or defer to the next milestone reviewer).
4. CHANGELOG.md: add a line if the ticket is user-visible.

### P6 — Commit (orchestrator)
Single commit per ticket: `feat(TCK-NNNN): <title>` (fix-cycle-only reruns:
`fix(TCK-NNNN): …`), including all product changes **and** the updated
plan/journal/state files — one commit tells the whole story of the ticket.
Then emit a 2–4 line progress summary to the user (what landed, notable findings).
Interruption-safety exception: at phase boundaries of long tickets the orchestrator
may make `chore(wip): TCK-NNNN phase=<phase>` commits; they are never squashed.

## 4. Dispatch brief template (verbatim skeleton for every sub-agent)

```
ROLE: <researcher|implementer|verifier|fixer|milestone-reviewer> for TCK-NNNN.
REPO: /Users/boyd/wip/ticket (git repo, branch main; do NOT commit/push/modify history).

READ FIRST (in order):
1. docs/plan/CONVENTIONS.md            — process knowledge, code/test conventions.
2. docs/tasks/TCK-NNNN-<slug>/spec.md  — your implementation contract.
3. docs/tasks/TCK-NNNN-<slug>/ticket.md — scope + acceptance criteria.
4. docs/SPEC.md                        — product spec (sections cited by the ticket).
5. docs/plan/journal/TCK-NNNN.md       — brief + prior runs (do not re-do work).
<prior-ticket journals / specific SPEC sections / research findings as needed>

TASK: <precise task statement; for implementers: "implement spec.md in full,
including its Tests section"; for verifiers: "verify each Acceptance criterion
literally with commands + evidence; then full suite; then diff review">.

CONSTRAINTS: stay inside the ticket's scope; log deviations in your report with
rationale; never edit docs/plan/STATE.md; never git commit; append (do not rewrite)
your report to docs/plan/journal/TCK-NNNN.md under "## Run <n> — <role> (<date>)"
and return the identical report as your final message.

REPORT FORMAT (markdown): Summary · What was done (files, commands) · Evidence
(command → output excerpts) · Test results (suite output tail) · Deviations/risks ·
Verdict (PASS|FAIL|N/A + numbered findings if FAIL).
```

## 5. Execution order

```
M1: 0001 0002 0003 0004 0005 0006 0007 0008 0009 0010 0011 0012 → GATE-1
M2: 0013 0014 0015 0016 0017 [CUTOVER] 0018                     → GATE-2
M3: 0019 0020 0021 0022 0023 0024 0025 0026 0027 0028           → GATE-3
M4: 0029 0030 0031                                              → GATE-4 (release)
```

Milestone gates (dispatch a **milestone-reviewer**; pipeline pauses until PASS):
run every cross-ticket flow end-to-end as a user/agent would (per SPEC §6 workflow
and the README quickstart once it exists), sweep docs/help for lies, curate
CONVENTIONS.md, update CHANGELOG + version, and confirm the next milestone's
tickets are still accurately scoped (spec drift → logged deviations or new
questions in `docs/QUESTIONS.md` for the human).

## 6. STATE.md schema (maintained exactly)

```markdown
# Autonomous Execution State
updated: <ISO-8601>
current: TCK-NNNN          # next ticket to work (or GATE-n / DONE / BLOCKED)
phase: P0|P1|P2|P3|P4|P5|P6
attempts: {implement: n, fix: n}     # current ticket only
cutover: pending|done (<commit>)     # §8 dogfood switch
gates: {G1: pending|done, G2: …, G3: …, G4: …}
blocked: none | <explanation>
## History
| ticket | verdict | fix cycles | commit | note |
## Deviations
| ticket | change | rationale | spec-updated? |
```

## 7. Restart protocol (session start ritual — run every session, no exceptions)

1. `git log --oneline -10` and `git status --short` in `/Users/boyd/wip/ticket`.
2. Read `docs/plan/STATE.md`, then `docs/plan/AUTONOMOUS-PLAN.md` (this file), then
   the current ticket's journal.
3. **Working-tree triage** (uncommitted changes present):
   - STATE.phase = P2/P4 (implementation in flight): dispatch a verifier-style
     **assessment agent** with the WIP: "is the working tree a coherent, suite-green
     continuation of the journal?" → **green**: resume at the phase STATE names.
     **red/broken**: `git checkout -- .` (or `git reset --hard HEAD` if untracked
     build junk), restart the ticket at P0 — journals preserve the lessons.
   - STATE.phase = P3 (verification was in flight): simply re-dispatch P3 fresh.
   - STATE.phase = P5/P6: complete bookkeeping + commit, then continue.
4. If STATE says `BLOCKED` → surface to the human; do not proceed silently.
5. If STATE and git disagree (e.g. commit exists but STATE stale), **git wins** for
   history; reconstruct STATE from `git log --grep=TCK-` + journals.

## 8. Dogfood cutover (after TCK-0017 is committed, before TCK-0018)

The moment the product can adopt its own backlog (README of docs/tasks promises this):

1. Orchestrator runs: `cargo run -- init TCK --path . --task-dir docs/tasks`
   (or the installed binary), then `ticket sync` → auto-import adopts the 31
   hand-authored `ticket.md`/`spec.md` into `.ticket/ticket.db`; sync exits clean.
2. Verify a couple of tickets read back identically (`ticket task TCK-0004`).
3. Mark `cutover: done (<commit>)` in STATE.md (chore commit).
4. From TCK-0018 on: all ticket status moves go through the real CLI; agents'
   briefs add "ticket status moves: use the CLI, never hand-edit mirror files".
   `docs/tasks/` becomes generated output — expect a one-time canonicalization
   diff, noted in the journal.

## 9. Deviations, spec changes, and halts

- **Deviation** (implementation reality ≠ spec detail): allowed when small and
  local; must appear in the implementer report + STATE `## Deviations` + journal.
  If it contradicts SPEC.md, the implementer also updates SPEC.md in the same change
  with a `Changelog` entry — the spec is never allowed to drift silently.
- **New uncertainty discovered mid-ticket**: researcher dispatch or, if it needs a
  human decision, append to `docs/QUESTIONS.md` (product format: question +
  suggestions) and continue with the recommended option marked `(interim choice)`.
- **Halt conditions**: 3+2 failed fix cycles (§3 P4); a dependency between tickets
  turns out unmet; environment breaks irrecoverably (toolchain, disk). On halt:
  `BLOCKED` in STATE + WIP commit + clear message to the human.

## 10. Quality bar checklist (verifiers and gates enforce; "no knife edge")

- [ ] Full suite green: `cargo test` (+ feature builds from TCK-0029, SPA checks
      from TCK-0019/0023), `cargo clippy -D warnings`, `cargo fmt --check`.
- [ ] Every acceptance criterion exercised by a real command, evidence captured.
- [ ] No panics reachable on CLI paths (`unwrap`/`expect`/indexing audited; errors
      flow through `TicketError` with actionable messages and right exit codes).
- [ ] No scope creep in the diff; deviations logged.
- [ ] Help text complete and truthful for everything added (`--help` per command).
- [ ] Regression: previously golden outputs (TCK-0009 contract) unchanged unless
      the ticket explicitly bumps `MD_FMT_VERSION`.
- [ ] Docs current: README (once it exists), CHANGELOG, build docs, skill sync.
- [ ] Seed corpus/fixtures committed so any fresh clone reproduces the suite.

## 11. Environment anchors

- Repo: `/Users/boyd/wip/ticket` · branch `main` · macOS darwin 25.5.0 arm64.
- Toolchains: rust via rustup (TCK-0001 P1 verifies/installs), node+npm only needed
  from M3 (TCK-0019/0023 handle; check availability at those P0s).
- Network: cargo/npm fetches allowed; no other external services required
  (M4 model download optional and feature-gated).
- `docs/QUESTIONS.md` is the human-decision inbox; check it at every gate.

## 12. Kickstart

A cold orchestrator session does §7 (ritual), then for `STATE.current` runs
P0 → P6 of §3, in §5's order, until `STATE.current = DONE` (GATE-4 passed =
release-ready). The user may say "continue the plan" at any time — that phrase
always means: run this section.
