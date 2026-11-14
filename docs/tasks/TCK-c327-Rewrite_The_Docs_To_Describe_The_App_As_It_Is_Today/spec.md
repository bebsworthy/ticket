# TCK-c327 — docs rewrite: inventory + proposed outline

## Inventory (current / stale / historical)

| Doc | Verdict | Notes |
|---|---|---|
| README.md | **stale** | "Status: v1 shipped", `PRJ-0001` sequential ids, `q-000001` question ids, no claim/next/order/plan/assets/migrate/merge driver, gates block duplicated from AGENTS. |
| docs/ARCHITECTURE.md | mostly current, cluttered | Module map + invariants track TCK-0138. Stale: "31 build journals", "~690 tests at v1", §7 v1 traceability table (TCK-0001…0031), "Post-v1 TCK-0032–0039". Every row carries ticket provenance; §3/§4 are dense changelog-prose. |
| docs/CONVENTIONS.md | rules current, framing historical | Rust/test rules + gotchas mostly valid. Stale: "Process" (sub-agents, STATE.md, AUTONOMOUS-PLAN), "Promoted from docs/plan", repo path, layout list (missing ~15 modules), `feat(TCK-NNNN)`, "M1/M2 drift trap" gotcha (resolved, history), node versions, ZCode-harness notes. |
| docs/build.md | mostly current | Stale: "once held a placeholder", "M3 dev loop", "v1 accepts it", Q-031 refs. |
| docs/SPEC.md | **current contract, stale edges** | Body tracks schema 17/MD_FMT 9. Stale: header (v0.3.3 / 2026-08-25 / "question log empty"), §1 non-goal "JSON export only in v1", §2 diagram (`PRJ-0001`, 3 files), §2.1 "React or Svelte (final call at M3)", §5.1 `config.toml version = 1`, §5.4 "M4" heading, §8 skill flag `--skill` (live: `--agent`), §11 Milestones M1→M4, §12 Risks. Ticket refs/q-ids inline everywhere. Changelog at the end (0.9.5). |
| AGENTS.md | mostly current | Ground rules OK; points at `docs/plan/`+`HISTORY.md` and `docs/QUESTIONS.md` as "where things are". |
| docs/QUESTIONS.md | **historical** | Dated v0.3, 0 open; humans now answer via `ticket task <ID> question`. |
| docs/ux-review-web-ui.md | **historical** | TCK-0032 review of the early UI; most findings shipped. |
| docs/tasks/README.md | **stale** | Hand-authored v1 backlog table (TCK-0001…), "once M1 ships run ticket init". Lives in the dogfood task dir. |
| research/reports/* | historical | Competitor research. Leave. |
| docs/adr, docs/plan, docs/HISTORY.md, CHANGELOG.md | history | Keep as is. |
| crates/ticket/src/skill/SKILL.md | out of scope | Embedded in the binary (shipped output) — not a doc. |

Constraint found: the **frozen `--help` cites SPEC section numbers** (§2.1, §4.2–4.5, §5.3, §6, §7, §8, §9), so SPEC keeps its numbering.

## Proposed doc set

1. **README.md** (rewrite, ~120 lines) — what it is · install (`just install` / cargo) · quickstart with hash ids · core loop for agents (new → claim/next → desc/spec → questions → done) · the mirror & git (files, merge driver, `sync`) · web UI · agent skill · where to go next. Keep the human "AI Use Transparency" paragraph verbatim.
2. **docs/ARCHITECTURE.md** (rewrite) — §0 one-page model + invariants · §1 concepts · §2 module map (purpose only, no ticket provenance) · §3 key flows (write, import/sync, git checkout/pull, merge driver, serve/SSE, embeddings) · §4 on-disk layout + schema pointer (history list → "see store/schema.rs") · §5 contracts · §6 testing map (no counts) · §7 where the truth lives. Drop the v1 traceability table (link HISTORY as history).
3. **docs/CONVENTIONS.md** (rewrite) — repo & commit rules · Rust rules · testing rules (hermetic world, ids, actors, git tests) · gotchas grouped by area (environment, CLI/clap, mirror & sync, git, discussion, plan, SPA). Drop the Process section and resolved v1 gotchas.
4. **docs/build.md** (tighten) — committed dist, debug vs release, `TICKET_SPA_DIR`, dev loop (`just dev`, `npm run dev`), determinism, cache seam, CI jobs.
5. **docs/DEVELOPMENT.md** (new, short) — the hermetic dev world: `just dev` / `dev-env` / `dev-reset`, KITE seed, `just e2e`, probing rules. *(Or fold into build.md — your call.)*
6. **docs/SPEC.md** (accuracy pass, not a restructure) — fix the stale edges above; bump header to 0.9.6 with today's date; replace §11 Milestones/§12 Risks with a short "Implementation status" pointer (or keep §11/§12 as history-labelled); keep section numbers; leave inline TCK/q refs as provenance; CHANGELOG line.
7. **AGENTS.md** — refresh "Where things are" (no QUESTIONS.md, history as history); ground rules/build checked against justfile.
8. **Retire:** `docs/QUESTIONS.md` (delete — ticket questions replace it), move `docs/ux-review-web-ui.md` → `docs/history/` (or delete), replace `docs/tasks/README.md` with a 5-line "this is the live mirror, managed by ticket" note.
