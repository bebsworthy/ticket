# Journal — GATE-2 (M2 milestone review)

- Scope: TCK-0013..TCK-0018 complete (comments, re-anchoring, questions,
  FTS5 search, auto-import + adoption, conflict resolution + full sync) +
  dogfood cutover (plan §8 executed: 31/31 adopted, links recreated,
  c42b7cd).
- Reviewer authority: verify E2E on the built binary, sweep docs vs
  reality, apply small hardening fixes in the gate's allowance (GATE-1
  precedent), record M3 brief adjustments. Anything larger → findings with
  owners.
- Exit: PASS → M3 (TCK-0019..0028) unblocked; FAIL → halt conditions per
  plan §9.

## Outcome — PASS (2026-08-25)

- Verdict: **PASS** — M2 releasable as a unit; M3 unblocked. Full E2E
  lifecycle on the built binary (comments + re-anchoring exact/fuzzy/drifted
  in one write, question batches with atomicity, FTS across all sources,
  auto-import on both channels, complete conflict matrix × both resolutions
  with lost+found, delete/restore/purge, second project + env resolution),
  docs sweep clean, gates 562/0 (+1 hardening test).
- Applied in-gate: import-note drifted-count hardening (+1 test, verified
  live on both channels); SKILL.md conflict-resolution loop (was teaching the
  M1 warn-only flow as current); README M2 status + sync/conflict workflow;
  CHANGELOG M2-complete heading + GATE-2 entry; SPEC header 0.3.3;
  CONVENTIONS M2 curation (both-sides convergence property, FTS store-helper
  rule, lost+found notes).
- Findings: 2 fixed (hardening + SKILL.md honesty); README/CHANGELOG/SPEC
  doc drift fixed; 3 deferred/on-record (foreign-tool conflict shape is the
  only both-sides path — positive property, curated; `:` in lost+found
  names; `answer --text` required — TCK-0015 v2 candidate unchanged).
- M3 P0 brief adjustments recorded below (per-ticket integration points,
  serve/API/SSE/ADR/SPA; no dependency-order problems found).

## Run 1 — milestone-reviewer (2026-08-25)

### Summary

GATE-2 executed in full: end-to-end SPEC §6 lifecycle on the built binary
(`target/debug/ticket`) in fresh /tmp sandboxes with injected `HOME` +
`TICKET_REGISTRY` (one continuous story across init → comments →
re-anchoring → questions → search → auto-import → conflicts → resolutions →
delete/purge → second project), a read-only dogfood audit at the live repo
root, a docs/help lie-sweep across the M2 surface, one small hardening fix
(applied + tested + live-verified), CONVENTIONS curation, and the full gate
suite fresh. **Verdict: PASS** — M2 is releasable as a unit and M3
(TCK-0019..0028) can start.

#### E2E gate table (built binary, exit codes captured at every step)

| step | result |
|---|---|
| init (idempotent shape, schema 2) + skill hint stderr | ok |
| task new + desc set (summary line contract) | ok |
| comment add ×3 (extraction-is-truth, char anchors; bad anchor → exit 1 with real bounds) | ok |
| desc rewrite re-anchoring 1 exact + 1 fuzzy (original quote kept) + 1 drifted — `comments: 2 re-anchored (1 fuzzy), 1 drifted` | ok |
| comment close/reopen/edit/remove; `list --all` tombstone row | ok |
| question add JSONL ×2; invalid line 2 of 3 → exit 1 `line 2:`, nothing inserted (atomicity) | ok |
| approve --suggestion / answer --text → answered; resolve ×2; resolve-on-resolved → exit 1; questions.md generated view | ok |
| search: hyphenated token `kebab-case-word`, scope filters (comments/questions/spec/title), `«»` snippets, empty → `_None._`, `--json` shape | ok |
| hand-edit ticket.md → `sync` auto-import (`imported: 1`) AND mutating-op path (`note: imported:`) | ok |
| both-sides conflict (hand edit + foreign-tool DB write) → sync exit 2 + two byte-pinned resolve commands → `--keep-file` (file wins, `release changed`) → sync exit 0 | ok |
| second both-sides conflict → `--keep-db E2E-0001:ticket.md` → hand edit archived to `.ticket/lost+found/…` BEFORE overwrite → sync exit 0 | ok |
| deleted-with-recorded-hash (GATE-1 named case): rm → conflict; `--keep-file` exit 1 with pointer; `--keep-db E2E-0001:*` regenerates | ok |
| unparsable ticket.md → conflict; `--keep-file` exit 1 (nothing applied); `--keep-db` archives + regenerates | ok |
| questions.md hand edit → conflict (Q-034); `--keep-file` refused pointing at `--keep-db`; `--keep-db` archives | ok |
| sync clean exit 0 (stale informational line non-blocking, correct) | ok |
| delete → restore (exact state) → `delete --purge --yes-purge` (cascade counts, dir removed) | ok |
| second project in the same registry; `TICKET_PROJECT` env, `--project` flag, walk-up resolution; `project list` shows both | ok |

Notable positive property verified: sequential CLI writes **cannot** produce
a both-sides conflict — every mutating command imports a drifted file first
and converges (TCK-0017 by design). Real both-sides conflicts need a crash
window or a foreign tool writing the DB (the E2E used the repo's own test
shape: a direct sqlite UPDATE). Curated into CONVENTIONS.

#### Dogfood state (repo root, read-only)

`ticket sync` → exit 0, `clean: 31`; `ticket list --all` → 31 tickets
(18 done incl. TCK-0018, 13 backlog); `ticket search "re-anchoring"` → 6
matches, `"lost+found"` → 2 (adopted rows ARE indexed — cutover adoption
reindexed); `ticket task TCK-0004` renders with the full re-created link
graph; git status clean apart from orchestrator STATE.md bookkeeping and
this journal.

#### Docs sweep (per-file)

- **SPEC §4.2/§4.3/§5.2.1/§6 vs reality**: every claim spot-verified live
  (§4.2 anchor/drift semantics incl. fuzzy keeping `src_text`; §4.3
  lifecycle guards; §5.2.1 steps 1–4 exit-code trichotomy and
  narrow-import-surface; §6 tree + §6 comment line as amended by 0.3.3).
  No SILENT drift: every M2 divergence is in STATE's Deviations table with
  its adjudication (comment `--status all`/`--all`, `--to` required,
  answer `--text`, FTS tokenizer notes in `search --help`, conflict-report
  additive shape, etc.). SPEC header version lifted 0.3 → 0.3.3 to match
  the changelog's top entry (header-only curation).
- **Help pages**: `sync --help` (flags, path forms, picker gating, exit
  rule), `search --help` (FTS5 syntax, cap, CJK note), `comment add --help`
  (chars-not-bytes, extraction-wins) — all truthful vs live behavior;
  GATE-1 finding 3's wording fix landed in TCK-0017 as directed.
- **SKILL.md**: exit-code table already M2-correct; the Mirror-rule section
  still taught the M1 flow and claimed auto-import "arrives with the M2
  sync engine" — a lie as of TCK-0017/0018. Rewritten to the live loop
  (auto-import note, conflict commands, lost+found, agent guidance); the
  sync test (command-list ⊆ clap tree) stays green.
- **README**: said "M1 shipped" and taught M1 hand-resolution — updated to
  M2 status + the auto-import/conflict-resolution workflow + comment/
  question/search quickstart lines.
- **CHANGELOG**: TCK-0013..0018 entries accurate vs journals and commits
  (counts 400/433/456/492/534/561 line up); heading said "M1 complete" over
  the M2 block — added the M2-complete heading + the GATE-2 entry.
- **CONVENTIONS**: M1 drift-trap entry annotated resolved (verified);
  added the M2 group (both-sides convergence, FTS store-helper rule for
  any new mutation path — M3 serve/API included, lost+found `:` naming).
- **QUESTIONS.md**: empty, correctly pruned. **No addition**: nothing at
  this gate needs a human — the one open product-format call (React vs
  Svelte, SPEC §2.1 "final call at M3 kickoff") already has its decision
  vehicle in TCK-0022's ADR (with fallback) per TCK-0023's own text; it is
  brief material, not a human inbox item.

#### Hardening applied in-gate (small, tested)

- `crates/ticket/src/mirror/import.rs` — the `imported:` note's re-anchor
  segment printed only two of the three counts (`comments: N re-anchored
  (M fuzzy)`, dropping `, K drifted`), while the frozen TCK-0014 content
  summary prints all three — an import that drifted a comment reported
  nothing (E2E-observed live). `ImportNote` gains `reanchor_drifted`; the
  markdown segment and JSON now carry all three counts under the same
  considered>0 gate, byte-matching `render::content_summary`'s shape.
- `crates/ticket/tests/import.rs` — existing loose pin tightened to the
  full segment; new test `import_note_reports_drifted_comments` (hand edit
  that drifts a planted comment → `0 re-anchored (0 fuzzy), 1 drifted` +
  JSON `reanchor_drifted: 1` + stored `drifted` asserted). Live-verified on
  the rebuilt binary through BOTH channels (mutating-op `note: imported:`
  and the `sync` report).

### Findings

1. **Minor — FIXED in-gate (hardening).** Import-note re-anchor segment hid
   drift (above). Fixed + tested (561 → 562) + live-verified.
2. **Minor — FIXED in-gate (docs honesty).** SKILL.md taught the M1
   warn-only mirror flow as current and promised auto-import for "M2" as
   future. Now teaches the live loop incl. the conflict-resolution
   commands and lost+found (the thing GATE-1 said agents would need taught
   once it existed).
3. **Minor — FIXED in-gate (docs honesty).** README status line + drift
   workflow described M1; CHANGELOG heading mislabeled the M2 block; SPEC
   header lagged its changelog. All aligned.
4. **Reported — positive property, curated, no action.** Both-sides
   conflicts are unreachable through sequential CLI use (import-first
   converges); they arise from crash windows or foreign DB writes.
   CONVENTIONS now records the shape (with the `conflicted()` fixture
   pointer) so M3 agents write correct E2E probes.
5. **On record — no action v1.** lost+found filenames contain `:`
   (unix-legal, Windows-hostile; TCK-0018 journal). `question answer
   --text` required (stdin answers unreachable — TCK-0015 MINOR v2
   candidate; agents use `--text`, unaffected). `list` Rel-column
   cosmetics (GATE-1 finding 5) unchanged at MD_FMT_VERSION 1.
6. **Audit — clean.** No `unwrap`/`expect`/`panic!` on M2 CLI paths (only
   the adjudicated `now_utc()` constant-format self-check, pre-existing).

### M3 brief adjustments (for the P0 briefs)

No dependency-order problems: 0019 → 0020 → {0021, 0022, 0023} →
{0024..0028} holds; ID order remains a valid topological order.

- **TCK-0019 (serve + embedded assets):** keep the flagged research phase
  (rust-embed build choreography: assets dir must exist at compile time —
  placeholder `index.html` day one). **Critical integration point:** API
  writes must route through the same command cores the CLI uses
  (`*_with` functions), NOT raw store calls — otherwise clean hand edits
  turn into conflicts (no import-first pass) and FTS silently drifts
  (CONVENTIONS "FTS index correctness rides the store helpers"). From this
  ticket on, SPA build checks join the §10 gates (`npm run build` + its
  checks in justfile/CI); node+npm availability check at P0 (plan §11).
- **TCK-0020 (JSON API):** the twin-DB parity harness is load-bearing
  (CONVENTIONS) — acceptance core. `sync` surface: audit = read-only GET;
  auto-import/adopt/resolve are mutating and must be POST-only (a GET must
  never import). Sync-conflict 409s should carry TCK-0018's byte-pinned
  resolve-command strings in `details.commands` (TCK-0023 renders them
  verbatim). Same envelope, same error codes → HTTP mapping (404/409/422).
- **TCK-0021 (SSE):** `PRAGMA data_version` does not change for a
  connection's own writes — the cross-process poller needs its own
  dedicated read connection. The in-process emit hook rides the `*_with`
  cores (see 0019) and must be non-blocking (bounded broadcast; store code
  is sync). `{id, rev}` payloads; `Last-Event-ID` resume; fallback refetch.
- **TCK-0022 (ADR spike):** the ADR also owns the React-vs-Svelte final
  call (SPEC §2.1 "final call at M3 kickoff" lands here, per TCK-0023's
  own dependency on the "ADR pair decision") with an explicit fallback.
  Selection→anchor gotcha for the matrix: browser selections are UTF-16
  code units; the CLI anchors are CHAR-based L-C on the canonical doc
  (TCK-0013 multibyte tests are the cross-check — surrogate pairs must not
  corrupt positions). Prototypes need node — check availability at THIS
  ticket's P0, not only 0023's. Timebox: 3 days (spec).
- **TCK-0023 (SPA foundation):** consumes 0019's rust-embed contract
  (`spa_dist`, dev proxy). Conflict-409 rendering verbatim (0018 strings).
  Sanitization bar: no unsanitized `innerHTML`. CI/justfile gains the SPA
  checks (see 0019) — this ticket is where they must actually pass with
  real content.
- **TCK-0024 (Kanban):** closed_at set/clear (§4.1) comes free iff moves
  ride the shared cores (see 0019); optimistic PATCH + rollback on error;
  SSE reorder; blocked indicator via derived `blocked_by`.
- **TCK-0025 (editor):** "byte-exact round-trip" = post-canonicalization
  bytes (TCK-0005 canonicalizer: CRLF/BOM/trailing newline — preview should
  show the canonical form). Spec/desc saves should surface the reanchor
  report (`reanchor` JSON object; summary shape `N re-anchored (M fuzzy),
  K drifted` — uniform across channels since the GATE-2 hardening).
- **TCK-0026 (commenting UI):** anchor cross-check against TCK-0013
  extraction on the canonical doc is the acceptance core; drifted notices
  never hidden; parity suite stays green (comments never in the mirror).
- **TCK-0027 (Q&A panel):** the TCK-0015 CLI guard set is the source of
  truth: approve/answer on resolved → Invalid; re-approving the SAME
  suggestion → Invalid; approving a different suggestion allowed (the
  acceptance's "multi-approve" means different suggestions). Free answer
  overwrites the slot (v1). Empty-state copy teaches the loop (spec has
  it).
- **TCK-0028 (themes/links):** slug preview must match the server's
  derivation (parity test); theme-delete 409 lists referrer ids (tombstones
  block — TCK-0008); chain endpoint on a 4-deep fixture.

### Test results (tail)

```
cargo test                                 → 562 passed, 0 failed
  (baseline 561 at baee159 + 1 new: import_note_reports_drifted_comments)
cargo clippy --all-targets -- -D warnings  → Finished, clean
cargo fmt --check                          → clean
scripts/check-goldens.sh                   → no golden-file changes
cargo +1.85 check --all-targets            → Finished, clean (MSRV)
just check                                 → green (test → clippy → fmt → check-goldens)
```

### Verdict

**PASS** — M2 is releasable as a unit. Comments/anchoring/re-anchoring,
the question lifecycle, FTS search, auto-import + adoption, and conflict
resolution hold together end-to-end on the built binary with truthful
help, honest exit codes, a never-destroy mirror contract, and the full
§5.2.1 policy live; the dogfood repo (31 tickets post-cutover) audits
clean and searchable. The gate's own deliverables (hardening + test,
SKILL.md/README/CHANGELOG/SPEC alignment, CONVENTIONS curation, M3 brief
adjustments) are in the tree with the suite green at 562/0. M3
(TCK-0019..0028) is unblocked; the one M3-kickoff product call (SPA
framework) already has its decision vehicle in the TCK-0022 ADR.

## Outcome — PASS (2026-08-25T16:00:00Z)

- M2 releasable; M3 (TCK-0019..0028) unblocked. Commit a97faf1
  (hardening + docs; 562/0 gates).
- Hardening: `imported:` note now reports drifted comments uniformly with
  the frozen content summary (was dropping `, K drifted`).
- Docs brought current in-gate: SKILL.md mirror/conflict loop (live flow),
  README M2 status + workflow, CHANGELOG M2-complete heading, SPEC header
  0.3.3, CONVENTIONS M2 curation (+ foreign-tool fixture shape for
  both-sides conflicts).
- M3 brief adjustments recorded (0019 API rides *_with cores + SPA checks
  join §10 gates + node check at P0; 0020 parity harness + 409
  details.commands = 0018 strings; 0021 data_version dedicated read
  connection; 0022 ADR owns React-vs-Svelte + UTF-16 surrogate anchor
  mapping; 0023 rust-embed + verbatim conflict rendering + sanitization;
  0024-0028 shared-cores closed_at, canonical round-trips, anchor
  cross-check vs TCK-0013, TCK-0015 guard set as truth, slug parity +
  delete-guard 409). No dependency-order issues. No QUESTIONS.md additions.
- STATE: G2 done → current TCK-0019/P0.
