# Journal — GATE-3 (M3 milestone review)

- Scope: TCK-0019..TCK-0028 complete (serve + embedded SPA, JSON API, SSE
  change feed, ADR spike, SPA foundation, kanban board, ticket editor,
  anchored commenting UI, Q&A panel, themes + links UI) — the whole SPEC §7
  web surface.
- Reviewer authority: coherence review, full gate re-runs, whole-product
  integration probes (hermetic spawned servers + a real-browser harness),
  ONE sanctioned in-gate hardening (the banked warm-switch cache-staleness
  item), M4 brief adjustments. README/SPEC/CHANGELOG gaps are REPORTED for
  the orchestrator (this gate may not edit them).
- Exit: PASS → M4 (TCK-0029..0031) unblocked; FAIL → halt per plan §9.

## Run 1 — gate reviewer (2026-08-26)

### A. Milestone coherence review

**SPEC §7 vs what shipped (release 3).** Every §7 promise is live and was
re-verified through the real product this gate (probe details in C):
`serve` (loopback axum, embedded SPA, graceful shutdown), project
switcher, Kanban DnD (4+2 columns, optimistic + rollback), ticket editor
(canonical preview, byte-exact saves), anchored comments (selection →
`L-C` anchors byte-equal to CLI extraction per TCK-0026's verifier, plus
this gate's live comment probe), Q&A panel (the loop, both directions),
link management (picker, verbatim cycle warnings, chain line), theme CRUD
(manager with usage, slug parity, 409 referrers). The §7 "provisional
R&D spike" for commenting happened as ADR 0001 (CodeMirror 6 +
remark-position on Svelte 5) and the SPA is built on it.

**Journals ↔ CHANGELOG ↔ STATE ↔ README.** Cross-checked ticket by ticket:

- CHANGELOG's M3 block is accurate: test-count lineage (Rust 592→608→631→
  649→652→657→665; vitest 65→201; Playwright 4→39) matches every journal;
  claims re-verified live where they touch wire behavior (no-store scoping
  exact incl. SSE `no-cache` + assets `immutable` — see C; the 3200-deep
  chain survival is TCK-0028 Run 4's pinned regression, still in the
  suite). No overclaims found.
- STATE History/Deviations rows TCK-0019..0028 match the journals and the
  tree; every M3 divergence is adjudicated in the table (tower-http
  omitted, 501 stubs, fetch-transport SSE, per-kind picker exclusion,
  `data.warning` channel, `details.referrers` shape, iterative DFS
  rewrites …). No undocumented surfaces: the two API additions
  (`GET /api/questions` join, `GET /api/tasks/:id/chain`) are sanctioned,
  journaled, and CHANGELOG'd.
- **README — the one real doc gap (REPORTED, orchestrator applies; this
  gate may not edit it):** the status line still says "**M2 shipped** …
  M3 adds the web UI", and the file contains **no mention of `ticket
  serve`, the SPA, or the HTTP API at all** — a new user cannot discover
  the web UI exists. Needed: status → M3 shipped; a "Web UI" section
  (`ticket serve` → http://127.0.0.1:7878, what the board/editor/
  questions inbox do, the CLI↔web loop in one paragraph); a line noting
  `serve --help` and that agents keep using the CLI (`--json`), humans
  get the browser. Also stale: the gates blurb lists only the Rust gates
  — `just check-spa` (+ Playwright) has been a §10 gate since TCK-0023.
- SPEC minor staleness (on record, low): §2.1 still says "axum +
  tower-http" (tower-http omitted — adjudicated journal-only, the dep
  list is illustrative) and "Frontend: React or Svelte (final call at M3
  kickoff)" (the call is made: ADR 0001, Svelte 5); §7 still phrases the
  commenting spike as future ("must evaluate… before custom-building").
  None contradict the record; the ADR + deviations table carry the truth.
- `serve --help` truthful (verified byte-level against live behavior);
  QUESTIONS.md correctly empty — nothing at this gate needs a human
  decision (the one banked product call — `?all=1` — stays a judgment
  item for M4, below).

### B. Full gates (re-run from scratch, exact counts — pre-hardening)

1. `cargo test` — **665 passed / 0 failed** across 50 result lines.
2. `cargo clippy --all-targets -- -D warnings` — clean.
3. `cargo fmt --check` — clean.
4. `scripts/check-goldens.sh` — `no golden-file changes`.
5. `cargo +1.85 check --all-targets` — clean (MSRV).
6. `just check-spa` — npm ci ✓ · tsc clean · vitest **201/201** · build ✓
   · budget **77.3 KB gzip ≤ 300 KB**.
7. `cd spa && npx playwright test` — **39/39** (incl. the dogfood
   read-only smoke spec; repo unmutated before/after).
8. dist determinism — the gate-6 rebuild reproduced the committed dist
   **byte-identically** (git status empty of dist entries after rebuild).

All eight green before any reviewer change.

### C. Whole-product integration probes (hermetic worlds, spawned servers)

Bash-side header probe (spawned server, curl): `/api/tasks` →
`cache-control: no-store` · `/` → `public, max-age=300` · hashed asset →
`public, max-age=31536000, immutable` · `/api/events` → `text/event-stream`
+ `no-cache` · deep-route fallback → `no-cache`. **TCK-0028's no-store
fold is scoped exactly as claimed.**

Browser probes: a throwaway Playwright harness (temp spec, deleted after
the run — the pipeline's established verifier pattern) over a spawned
server on a two-project hermetic world (GTA primary + GTB secondary):

- **P1 — the full loop, one continuous flow: PASS.** SSE-connected board →
  CLI `task new` → card appears live (no reload) → opened in the web →
  description edited as a BOM-prefixed, unterminated draft → Save → the
  toast carries the CLI-shaped summary and the pane converges clean →
  **CLI `desc get` returns exactly the canonicalized bytes**
  (`BOM stripped, one trailing \n`) → CLI `question add` → inbox row +
  nav badge bump live → row click → focus pulse → web Approve → CLI
  `question list --status answered` sees it → CLI `resolve` → the web
  card collapses to the resolved chip live. Every beat of the concept's
  centerpiece held in one story, agent-side and human-side.
- **P2 — cross-surface invariants: PASS.** Theme rename **in the web
  manager** relabeled the manager row and the other tab's board chip
  live (SSE, two contexts, no reload; the detail sidebar keeps the slug
  selected — rename-safe). A CLI-added comment appeared **anchored** in
  the web detail (marker chip → thread popover with the exact text).
  The chain line reads `blocked by GTA-0005 ← GTA-0004` on the 2-hop
  fixture. Closing a cycle **from the web picker** rendered the banner
  byte-identical to the CLI's own `--json data.warning` on the same
  world (golden-captured via remove + CLI re-add).
- **P3 — cache/back-forward: PASS.** After viewing the inbox, navigating
  away, and resolving the question via CLI, browser Back re-fetched
  fresh state (row gone, badge dropped) — no cached-JSON replay;
  TCK-0027 F-new is dead via TCK-0028's no-store. Assets/SSE unaffected
  (header probe above).
- **P4 — warm project switch: FAILED pre-hardening, exactly as banked.**
  With GTA's caches warm, the switcher's in-SPA switch to GTB (no
  reload; window-marker proven) rendered **GTA's rows under /GTB**: the
  board showed GTA-0001..0007 with GTA's theme chip names, the theme
  filter listed GTA's registry, and GTB's own ticket never fetched.
  Precise stale-query record (code-confirmed): `/api/tasks?status=open|`
  `closed` (board lists), `/api/themes`, `/api/questions?status=open`
  (badge) and `?status=open&status=answered` (inbox), and the per-card
  `/api/badges/<id>` family — every project-scoped query key carried no
  project code, so cached entries survived the route remount and
  `useQuery` served them without refetch. Ticket-family keys are
  id-scoped by construction (ids embed the shortcode) but were
  un-scoped strings all the same. This is the item banked to GATE-3 by
  TCK-0027/0028 → fixed in-gate (D); P4 passes post-fix.
- **P5 — cold load of the secondary project: PASS.** Fresh browser
  context straight into `/GTB/q` and `/GTB`: only GTB's rows, correct
  deep links, zero ≥400 responses — TCK-0027's synchronous
  router-derived `X-Ticket-Project` (F2 fix) holds.

**Probe finding (documented blind spot, sharpened — MEDIUM, on record for
TCK-0031):** external (CLI-process) **theme and link writes emit no SSE
event** (TCK-0021's adjudicated blind spot — no swept table), and the
documented mitigation "SPA fallback poll covers" **overstates: the
fallback poll only runs while the stream is PAUSED**. With a healthy
connection a mounted view stays stale **indefinitely** — observed live:
CLI `theme rename` left the open manager on the old name past 2.5 s
(forever, until reload/navigation; navigation heals because a fresh mount
refetches). Data is never wrong on the server and comments/questions/
tasks (the swept tables) all announce correctly — this is a display
freshness gap for two registries, not a correctness break. Folded into
the M4 brief (E).

**Dogfood (repo root, read-only):** `ticket sync --json` → ok, 31 clean /
0 conflicts / 0 missing / 0 extra; `ticket list --all` → 31 tickets,
TCK-0028 done, 0029-0031 backlog. No writes, tree clean apart from this
gate's sanctioned delta.

### D. Sanctioned in-gate hardening — the banked warm-switch item: DONE

**Warm-switch cache staleness: query keys now carry the project code.**

Scope held to the query-key layer exactly as banked; the SSE invalidation
graph was NOT restructured (the stop-condition was never near):

- `spa/src/state/queries.svelte.ts` — new `projectKey(code, path)` →
  `"<code>|<path>"` (null = registry/server-wide, unscoped);
  `invalidate()`/prefix matching strips the scope first, so **every
  invalidation site (feed.svelte.ts map + all local sweeps) keeps naming
  plain resource paths** — one matcher change, zero call-site churn.
- Every project-scoped `useQuery` call site keys through it: Board
  (themes + both group lists), TicketCard (`code` prop added; badges),
  Detail (show/desc/spec/themes/chain + the three question lists, via a
  local `key()` helper), Questions (inbox), Themes (manager table).
  `Root`/`ProjectSwitcher` (`/api/health`, `/api/projects`) deliberately
  stay unscoped (registry-wide), documented in place.
- The nav badge's project-scoped query moved into a new
  `QuestionsBadge.svelte` child, mounted under `{#key code}` — App mounts
  once per page load, so the remount-per-project is what gives each
  project its own badge entry (and its own mount tracking); testid and
  styling unchanged.
- Regression coverage at the level the suite uses:
  `tests/routes.test.ts` — **a warm in-SPA switch test** (two mocked
  projects answering different rows per header; warm the primary's
  board + themes, switch routes on the SAME mounted App, assert the
  fresh project's board/themes/inbox/badge rows and the absence of the
  prior project's — deterministic, stubbed fetch, no timers);
  `tests/feed.test.ts` — scoped-key unit (projectKey shape; a plain-path
  `invalidate("/api/tasks")` hits every project's scoped entries; exact
  matching unaffected). vitest 201 → **203/203**.
- The real-browser P4 probe went red → green across the change (the
  reproduction above → all five probes 5/5 post-fix, switch fetch
  immediate).

**All gates re-run after the hardening** (dist rehashed as expected —
`index-33bcd30d87d6.js` / `index-6e456ba59cc2.css`):

1. `cargo test` — **665/0** (against the rebuilt dist).
2. clippy `-D warnings` — clean. 3. `cargo fmt --check` — clean.
4. check-goldens — no changes. 5. `cargo +1.85 check --all-targets` — clean.
6. `just check-spa` — tsc clean · vitest **203/203** · build ✓ · budget
   **77.5 KB gzip ≤ 300 KB**.
7. `npx playwright test` — **39/39** (official suite; probe harness
   removed first).
8. dist determinism — a second full rebuild reproduced the rehashed dist
   byte-identically; **final `cargo test` re-run after that rebuild:
   665/0**.

Not reverted — the change stayed inside the key layer (one matcher + call
sites + one extracted component); no SSE/invalidation restructuring was
needed or done.

### E. M4 brief adjustments (report only — for the P0 briefs)

- **TCK-0029 (embedding runner):** all embedding write paths must ride
  the established post-commit seams (FTS reindex inside the txn —
  CONVENTIONS' store-helper rule; TCK-0021's emit hooks stay no-op
  headless) — a new indexer must never bypass `*_with` cores or fight
  WAL/busy_timeout, and background embedding writes must NOT bump
  `modified_at`/`revision` (they would spray phantom task SSE events).
  Node-free `cargo build` + the committed dist are load-bearing: the
  feature job must not touch them. Model ADR (0002) + sha256-pinned
  download per its spec. If embeddings ever need a project-scoped cache,
  reuse the GATE-3 `projectKey` pattern client-side.
- **TCK-0030 (`similar`):** any traversal over user-constructible input
  must be ITERATIVE — TCK-0028's lesson is now twice-learned
  (`chain_descend` + `reaches` both aborted the server process
  recursively); similarity walks over the ticket graph get the same
  treatment plus a depth/limit bound. Results surface through the house
  envelope; the stub's not-implemented error already names this ticket
  (cli_exec pins it). Bundle the API `?all=1` global removed-comments
  judgment here or at 0031 (existing banked judgment) — one decision,
  not two.
- **TCK-0031 (v1 hardening):** carry the existing banked items (init
  config atomic write/race; stale-index redeploy seam — confirmed still
  exact-`/`-300s + `emptyOutDir` wipe-on-rehash this gate; pty e2e;
  kill-point matrix; fuzz; perf) **plus one new item from this gate's
  probes**: external theme/link writes leave a CONNECTED SPA stale
  indefinitely (no swept table AND no poll while connected — C's
  MEDIUM). Cheapest sound fix: add themes/links aggregate fingerprints
  to the watcher's reconcile (the comments/questions pattern — tiny
  tables) or a low-frequency (≥30 s) `refetchVisible` while connected.
  Also still open from M3 records: TCK-0019's W1 early-signal race
  (LOW, optional), and the v2 candidates list (F2 control-char refusal
  wording drift, RF1 loadSuggestions generation guard, `answer --text`
  stdin, crash-guard key shared across tabs, referencer-fetch cap 50).
- **Docs for the orchestrator (not briefs):** README M3 status + Web UI
  section (A); SPEC §2.1/§7 staleness sentences; CONVENTIONS candidates:
  the project-scoped query-key convention (projectKey + scope-stripping
  invalidate) and the connected-SPA external-write blind spot.

### §10 checklist sweep

Suite green twice (pre/post hardening) · acceptance evidence re-taken
live on every cross-ticket flow · no new CLI paths (serve paths audited
by 0019-0028 verifiers; deep-chain aborts fixed + pinned) · diff = the
sanctioned hardening only · `serve --help` truthful · goldens unchanged ·
CHANGELOG current / README stale (reported) · fixtures unchanged.

### Verdict

**Verdict: PASS**

- All eight gates green at exact counts, before and after the in-gate
  hardening (Rust 665/0 ×3, vitest 201→203/203, Playwright 39/39 ×2,
  dist byte-stable rebuilds, MSRV/clippy/fmt/goldens clean).
- Coherence holds: journals ↔ CHANGELOG ↔ STATE ↔ tree agree; SPEC §7 is
  delivered and re-proven end-to-end; the one doc gap (README still
  describes M2 and never mentions serve/SPA/API) is reported for the
  orchestrator — a documentation honesty item, not a product break, and
  outside this gate's write allowance.
- Probes: the full loop, cross-surface invariants (verbatim cycle
  golden, anchored CLI comments, live theme rename), no-store
  back/forward, and cold-load all pass on the built product; the one
  HIGH-class defect found (warm-switch cross-project data bleed) was the
  pre-banked GATE-3 item and is **fixed in-gate with regression coverage**
  (real-browser red → green). The remaining probe finding (connected-SPA
  staleness for external theme/link writes) is MEDIUM, pre-documented in
  TCK-0021's adjudicated blind spot, display-only, with a cheap fix
  routed to TCK-0031.
- M3 is releasable as a unit: one binary serving the CLI, the JSON API,
  SSE, and the embedded SPA over one SQLite core, with parity by
  construction. M4 (TCK-0029..0031) unblocked; brief adjustments above.
