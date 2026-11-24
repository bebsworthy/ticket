## Names

"Stream" in commands and labels; "work streams" once in the help and skill introductions. Not "workstream".

| Where | Now | New |
|---|---|---|
| CLI | `ticket plan [set\|ready\|claim\|release\|clear]` | `ticket stream […]` |
| CLI | `next --stream S` | unchanged (help text drops "plan stream") |
| Output | `# Plan · 3 streams: …` | `# Streams · 3: …` |
| Output, web UI | `Unplanned todo` | `Todo in no stream` |
| JSON | `unplanned` | `no_stream` |
| Messages | `plan set · …`, `plan not saved`, `no stream "x" in the plan` | `stream set · …`, `streams not saved`, `no stream "x"` |
| Web UI | Plan tab, `/:code/plan`, `Go to plan` | Streams, `/:code/streams`, `Go to streams` |
| API | `/plan`, `/plan/streams/{name}/claim\|release\|next` | `/streams`, `/streams/{name}/claim\|release\|next` |
| SSE | `plan` event | `stream` event |
| Skill | "A **plan** splits work into **streams**" | "Split the work into **streams**" |

## Decisions (proposed)

1. **No `ticket plan` alias.** It would keep the collision. Skills installed in other projects fail on it until they are reinstalled.
2. **Old web links:** `/:code/plan` is replaced with `/:code/streams`, as `/history` is with `/timeline` (`canonicalPath`, `parseRoute`). A stored last view of `plan` (`ticket.spa.view.<CODE>`) reads as `streams`; otherwise it falls back to the last of Board and List.
3. **Tables keep their names** (`plan_streams`, `plan_stream_after`, `plan_items`). Users never see them; a rename needs a migration that older binaries cannot open. SPEC §4.7 says so.
4. **"Stream" also means the SSE stream** in the code and SPEC: write "event stream" there.

## Scope

- **Engine:** `plan.rs`, `store/plan.rs`, `cli/mod.rs`, `main.rs`, `task/order.rs`, `server/api.rs`, `server/events.rs`, `render/mod.rs`; the `parse_plan` fuzz target (with `fuzz/seeds`, `fuzz/regressions`, `fuzz.yml`).
- **SPA:** `Plan.svelte`, `lib/plan.ts`, `api/plan.ts`, `api/types.ts`, `router`, `lastView`, `ticketViews`, `TicketViews`, `Sidebar`, `paletteCommands`, `App`, the icon, the feed, test ids.
- **Skill:** 15 lines with `ticket plan` commands and the "Parallelize the backlog" section, in both `crates/ticket/src/skill/SKILL.md` and `.claude/skills/ticket/SKILL.md`.
- **Contracts:** goldens (`plan-*.md`, `help-tree.txt`, both root helps) with `MD_FMT_VERSION`; SPEC §4.7, §6, §7, §10 with the SPEC version; CHANGELOG.
- **Docs:** README, ARCHITECTURE, CONVENTIONS, DEVELOPMENT; `scripts/e2e-loop.sh`.
- **Do not rename:** unrelated uses of "plan" (asset and theme reconcile, question images, comment overlays, `planWrites`/`runPlan`, `cargo dist plan`, SQL query plans).
- **Leave as is:** ADRs, `docs/HISTORY.md`, `docs/plan/`, `docs/history/`, `research/`, past CHANGELOG and SPEC changelog entries, closed tickets. Open tickets that name the Plan view (TCK-f0k4, TCK-p727) get the new word when picked up.

## Checks

- `just check`, `cargo test --features embeddings`, `just e2e`, `just e2e-release`, `scripts/e2e-loop.sh`, and the perf leg (`perf.rs` times a plan claim).
- New tests: `/:code/plan` is replaced with `/:code/streams`, query kept; a stored `plan` last view opens Streams; `ticket plan` is a usage error.
- Final grep: no user-visible "plan" left except the agent's own plan.
