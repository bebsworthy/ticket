# Synthesis (Aug 2026, superseded by SYNTHESIS.md) — benchmarking `ticket` against the agent-native tracker landscape

*August 2026 · inputs: 11 product reports + the current-tree UI audit, all under `research/reports/`
(one report per product, repos cloned read-only under `research/<slug>/`). Companion:
[CURRENT-UI-AUDIT.md](CURRENT-UI-AUDIT.md) — hands-on KITE walkthrough of the working tree.*

---

## 1 · Who this is for (user profile)

**Primary persona — "Boyd, solo developer driving coding agents."**
Runs 2–4 local projects, each with one or more LLM coding agents (Claude Code, Codex CLI…) doing
the typing while he plans, reviews, and accepts. Lives in the terminal and one browser tab.
Wants: his agent to know what's next without being asked; to answer his agent's questions in
seconds from wherever he is; to see at a glance what's moving, what's blocked, what's waiting on
*him*; zero-host, zero-account tooling that stays in his git repos. `ticket` is explicitly built
for him (ARCHITECTURE §0: "the primary tracking interface for LLM coding agents") and already has
the two hardest primitives: a git-friendly markdown mirror agents can read *and hand-edit*, and
the questions loop (agent asks → human answers → agent proceeds).

**Secondary persona — "the human-only planner"**: same person on a non-coding project (or a
teammate) using the board as a calm personal kanban. Served by the same UI; none of the roadmap
below should regress them.

**Anti-persona**: teams wanting multi-user, assignments, SaaS sync. Out of scope by design
(single-user, loopback-only server); the roadmap must not drift there.

## 2 · Jobs to be done vs. current support

| # | Job (when … I want to …) | Today | Grade |
| --- | --- | --- | --- |
| J1 | *an idea hits me* — capture it in ≤5s from anywhere | `+ New` composer from every view; title-only create; toast | ✅ strong |
| J2 | *I open the tool* — see what matters now (urgent, unblocked, waiting-on-me) | board sorted by priority; questions badge; **but** priority invisible on cards, no ready-view, no activity feed | ◑ weak |
| J3 | *my agent asks* — answer/approve in seconds | questions inbox w/ tabs + inline answer, one-click approve; detail tab | ✅ strong (best-in-class idea) |
| J4 | *I pick the next thing* — know what can start now | `blocks` links exist; no ready view, no blocked-by-who on cards, CLI has no `ready` | ❌ gap |
| J5 | *I hand work to an agent* — it gets full context, does the work, reports back | skill install + mirror files; no briefing, no priming re-fire, no per-task "start here" bundle | ◑ gap |
| J6 | *the agent finishes* — I review and accept (agent-done ≠ accepted) | statuses end at done; no review/acceptance gate; spec exists but no acceptance criteria; questions partially cover it | ❌ gap |
| J7 | *I triage a pile* — bulk move/prioritize, filter, save the view | single-select; filters not in URL; no saved views; palette can't filter/sort | ❌ gap |
| J8 | *I come back after a week* — what happened while I was away | SSE live-only; no persisted activity log; closed-tickets collapse helps | ❌ gap |
| J9 | *I search* — find that ticket by a word in its body | FTS5 backend exists + `/api/search`; UI filters **titles only**; palette is ID/title jump; `similar` (embeddings) has an API route but no UI | ◑ gap |

The pattern: **capture and the human↔agent Q&A loop are already best-in-class; visibility
(what now / what changed), hand-off context, and acceptance are the gaps.** That matches exactly
where the competitor field is investing.

## 3 · The landscape in four clusters

Read reports for detail; repos under `research/<slug>/`.

**A. Best-in-class human tracker (the polish bar)**
- **Linear** — keyboard-first everything, ⌘K with inline property-setting, saved views, triage
  inbox, undo op-log, My-Issues focus ordering, sub-issue rollup, MCP server so agents act as
  users. [linear.md]

**B. Agent memory/CLI trackers (the model bar — what the *agent* side should look like)**
- **Beads (`bd`)** — 26.7k★. Dolt-backed graph in `.beads/`, `bd ready --explain` queue,
  `bd prime` context injection that re-fires after compaction, `bd remember` project memory,
  policy profiles for agent git-authority, human-approval gate dependencies. [beads.md]
- **Claude Task Master** — 28k★, quieting. PRD→tasks, dependency-aware `next` resolver, complexity
  analysis + expansion, MCP with tool-count profiles. Its `next` = J4 incarnate. [claude-task-master.md]
- **backlog.md** — 6.5k★, shipping daily, 162 dogfood tasks. Markdown tasks + acceptance criteria
  per item + project Definition-of-Done + managed AGENTS.md instructions + 19 MCP tools + a
  localhost web UI strikingly similar in spirit to `ticket`'s. The closest overall competitor.
  [backlog-md.md]
- **Trekker** — SQLite CLI w/ epics, `ready` with unblock lists, TOON token-efficient output,
  Claude plugin (26 MCP tools). [trekker.md]

**C. Agent kanban / mission control (the presence bar — watching agents work)**
- **Vibe Kanban** — the archetype (now sunset/community): worktree-per-card, agents update their
  own cards via MCP, live diffs, follow-ups, unread badges. [vibe-kanban.md]
- **Agent Kanban** — Ed25519 per-agent identity, leader/worker self-organization, decision prompts
  that pause runs with numbered options, human-as-read-only board philosophy. [agent-kanban.md]
- **KanBots** — Electron desktop, 11 agent CLIs in per-run worktrees, persisted agent-event
  streams with replay; cloud view is a separate paid stub. [kanbots.md]
- **Cline Kanban (`npx kanban`)** — the whole agent integration is *one injected system prompt*
  that reframes the agent as a board manager driving a JSON CLI; prerequisite-done → auto-start
  linked cards. [cline-kanban.md]
- **KaibanJS** — multi-agent DSL in code; `AWAITING_VALIDATION` status = "agent done ≠ human
  accepted" as a first-class state; per-card agent-activity (thinking/using-tool) on the face.
  [kaibanjs.md]

**D. Agent planning infrastructure**
- **PlanDB** — compound graphs (containment + deps), SQL-view readiness, atomic claims, handoff
  protocol, MCP/HTTP/CLI trinity. [plandb.md]
- **Beans** — flat-file markdown+frontmatter, GraphQL query engine, Bubbletea TUI, embedded web
  UI, per-bean Claude spawning. [beans.md]

## 4 · Capability matrix

Legend: ✅ strong · ◑ partial · ❌ absent. *ticket* column reflects the audited working tree.

| Capability | ticket | Linear | beads | Vibe Kanban | task-master | backlog.md | agent-kanban | KanBots |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Create from UI in ≤5s | ✅ | ✅ | ❌ (CLI) | ✅ | ❌ | ✅ | ✅ | ✅ |
| Keyboard-first (palette, cursor, sheet) | ◑ | ✅ | ◑ | ◑ | ❌ | ◑ | ◑ | ◑ |
| Card face: priority/age/blocked-by | ❌ | ✅ | n/a | ✅ | n/a | ◑ | ✅ | ✅ |
| URL/shareable filtered views | ❌ | ✅ | n/a | ✅ | n/a | ◑ | ✅ | ✅ |
| Saved views | ❌ | ✅ | ❌ | ◑ | ❌ | ❌ | ◑ | ❌ |
| Full-text search in UI | ❌ (titles only) | ✅ | ◑ | ✅ | ❌ | ✅ | ◑ | ◑ |
| Semantic "similar tickets" | ❌ (API only) | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ |
| Undo for destructive/fast ops | ◑ (moves) | ✅ | n/a | ◑ | ❌ | ❌ | ❌ | ❌ |
| Agent↔human Q&A loop | ✅ | ◑ | ◑ | ✅ (blocking Qs) | ❌ | ◑ | ✅ (decision prompts) | ◑ |
| Ready queue / "what can start" | ❌ | ◑ (blocked filter) | ✅ | ❌ | ✅ | ◑ | ◑ | ◑ |
| Agent reads/writes tasks (CLI+files) | ✅ | ✅ (API) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| MCP server | ❌ | ✅ | ❌ | ✅ | ✅ | ✅ | ✅ | ❌ |
| Agent context priming + re-fire | ◑ (skill install) | ❌ | ✅ (`prime`) | ◑ | ◑ | ✅ (managed block) | ❌ | ❌ |
| Agent presence/activity stream | ❌ | ◑ | ❌ | ✅ | ❌ | ❌ | ✅ | ✅ |
| Acceptance gate (agent-done ≠ accepted) | ◑ (questions only) | ❌ | ✅ (gate deps) | ◑ | ❌ | ✅ (criteria+DoD) | ✅ | ◑ |
| Agent identity / attribution | ❌ | n/a | ◑ | ❌ | ❌ | ❌ | ✅ | ◑ |
| Git worktree / execution isolation | ❌ (by design) | ❌ | ❌ | ✅ | ❌ | ❌ | ❌ | ✅ |
| Local-first, zero-host, single binary | ✅ | ❌ | ◑ (Dolt) | ◑ | ✅ | ✅ (Bun bin) | ❌ (Cloudflare) | ◑ (Electron) |
| Humans can hand-edit storage safely | ✅ (mirror+sync) | ❌ | ◑ (JSONL export) | ❌ | ◑ | ✅ | ❌ | ❌ |

`ticket` already owns three cells nobody else holds simultaneously: **local-first single binary +
human-hand-editable storage + a real agent↔human Q&A loop**. The roadmap defends that triangle and
closes the visibility/acceptance gaps.

## 5 · Prioritized roadmap

Effort: [T] ≤1 day · [M] a few days · [L] 1–2 weeks · [XL] multi-week. Every P0/P1 item is
SPA-only or additive CLI; none touch the frozen CLI tree, markdown contract, or migrations
(except where noted: new columns/tables need the append-only schema bump).

### P0 — finish the promises the UI already makes (ship this week)
1. **[T] Implement `esc → board` on detail** — the `?` sheet advertises it; `Detail.svelte:251`
   handles only ⌘S. (Audit F1)
2. **[T] Explicit Enter-to-create in the composer** — don't bet first-run success on implicit
   form submission; `title.onkeydown → submit()`. (F2)
3. **[T] Priority glyph on cards** — token-colored mark from `--tk-priority-*`, hidden for `none`.
   The board's default sort is priority; show it. (F3)
4. **[T] Board filters → URL query params** — bookmark/share/reload-stable views; prerequisite
   for saved views. (F4)
5. **[T] Fresh-ticket empty states** — description invite ("what does done look like?"), hide
   zero-count meta, soften `Questions (0)`. (F5)
6. **[T] Invalidate the registry query on task create** — switcher count went stale. (F9)
7. **[T] Nit sweep** — clickable questions-row body, relative time in question headers, `R3`
   release display, fix truncated filter placeholder + add the `/` kbd hint. (F7, nits)

### P1 — the speed & visibility layer (the Linear bar; ~2–4 weeks total)
8. **[M] Palette as a command surface** — copy ID/URL, switch project, filter by theme/release,
   set status/priority of the selected card, "new question on <ticket>", full-text jump (`/api/search`
   already exists — the UI never calls it; also closes J9's title-only search). (F6, J9)
9. **[M] Ready-queue view + blocked-by-who** — a `Ready` toggle/filter on the board (open ∧
   unblocked, priority-ordered — the exact SQL shape beads/task-master/PlanDB converge on), a
   "⛓ blocked by KITE-0002" tooltip on cards, and a small dependency strip in RelationsPanel. (F10, J4)
10. **[M] Activity feed v1** — persist mutations (already flowing through the EventHub) into an
    `events` table (schema bump) and render a project "Activity" view + an unread dot per ticket;
    this is the seed of agent presence (P2) and the Linear-inbox analogue. (J8, F11)
11. **[M] Multi-select + bulk actions** — `x` to select, shift-range, bulk move/priority via
    palette or toolbar; undo rides the existing toast+op pattern. (F12, J7)
12. **[M] Board grouping toggle** — group by theme (swimlanes) or release in addition to status
    columns; card face gains relative age ("3d"). (My fixture ticket KITE-0016 exists for a reason.)
13. **[M] `similar` surface** — a "similar tickets" panel on detail using the existing
    `/api/tasks/{id}/similar` route (embeddings build) with a graceful 501 fallback; kills
    duplicate-ticket creation, showcases a feature no competitor has. (J9)
14. **[T] Anchored-comment presence** — persistent highlight band + thread-count chip per pane;
    comments currently appear in no list surface. (F8)

### P2 — the agent-native layer (the moat; ~4–8 weeks, defines the product)
15. **[M] `ticket ready` (CLI twin of #9)** — `ticket ready` lists actionable tickets
    (open ∧ unblocked ∧ questions-resolved, priority-ordered) with `--explain` showing what blocks
    each deferred one; `--json` for agents. The single most-requested primitive across beads,
    task-master, trekker, PlanDB. Needs no schema change.
16. **[M] Priming that survives compaction** — extend `ticket skill install` to a managed,
    hash-checked AGENTS.md section (backlog.md pattern) plus a `ticket prime` ~1k-token brief
    (project map, ready queue, open questions count, conventions pointers) designed to be re-run
    by a SessionStart hook; `ticket skill check --update` for drift. (beads' highest-leverage idea;
    cheap because the skill pipeline exists)
17. **[M] Per-task agent briefing** — `ticket task <ID> brief` (and a "copy briefing" button on
    detail): compiles title/desc/spec/acceptance/links/open-answers into one paste-ready prompt
    for any agent. No execution engine, no worktrees — `ticket` stays the tracker; this is the
    hand-off contract. (J5; the Cline-Kanban lesson: instructions *are* the integration)
18. **[L] Acceptance criteria + review gate** — spec gains an optional `## Acceptance` checklist
    (markdown contract change ⇒ `MD_FMT_VERSION` + goldens in the same diff); detail renders it
    with checkboxes; a ticket cannot move to done while boxes are unchecked unless `--force`/UI
    override; project-level "definition of done" prepended to new specs (backlog.md's biggest
    review-quality lever). Consider an explicit `review` status or a question-linked done gate
    (KaibanJS `AWAITING_VALIDATION`) — decide via `docs/QUESTIONS.md`.
19. **[L] Agent presence & identity** — build on #10's events: agents declare runs
    (`ticket task <ID> start --agent <name>`), the card face shows "🤖 <agent> working since 14:02",
    the activity view filters by agent; attribution is a plain string field, not crypto
    (agent-kanban's Ed25519 is over-engineering for a single-user local tool — take the *concept*
    of identity, skip the machinery).
20. **[M] MCP server over the same cores** — stdio, ~6 tools (`list_ready`, `get_task`,
    `create_task`, `update_status`, `add_question`, `answer_question`), default-minimal with a
    count profile (task-master's `TASK_MASTER_TOOLS` pattern); the CLI tree stays frozen — MCP is
    an additive surface. Native alternative: keep CLI-only and lean on #16/#17; MCP is justified
    mainly because every competitor item above ships one and agent harnesses auto-wire it.
21. **[M] Human-approval gate dependencies** — a `blocked-by:external/human` link flavor that
    unblocks only via an explicit UI action (beads' gate deps; agent-kanban's decision prompts) —
    reuses questions UX for "the agent may not proceed until I click".

### P3 — bets (deliberately deferred)
22. **Execution integration** (worktree-per-card, run-in-agent buttons, live diffs à la Vibe
    Kanban/KanBots) — a different product weight; revisit only after P2 makes hand-off (#17) and
    acceptance (#18) excellent. The `brief` + activity work is the honest 20% of this 200%.
23. **Saved views & project templates** (named filter/group presets serialized into the mirror —
    Linear's views, backlog.md's roadmap template). P1 #8/#14 build the substrate.
24. **Sub-issues / epics rollup** (Linear) — the graph store already has parent-shaped links;
    rollup status is additive. Watch demand; epics may be a theme-filter today.
25. **Cost/token accounting per task** (KaibanJS/KanBots) — only if execution integration lands.
26. **Semantic memory** (`bd remember`-style project Q&A over embeddings) — the embeddings
    foundation exists; park until `similar` proves daily value.

### Explicit non-goals (guardrails that keep the product coherent)
- No multi-user/RBAC/assignees; no hosted service; no Dolt-style storage switchover (beads'
  coupling is a cautionary tale); no CLI-tree bloat (beads' 70+ commands) — new verbs go behind
  existing nouns (`task`, `ready` as a view verb, MCP); no board becoming an execution engine;
  frozen contracts (CLI tree, markdown format, exit codes) move only with their documented
  co-change rituals.

## 6 · Suggested sequencing

| Wave | Contents | Why now |
| --- | --- | --- |
| 1 (days) | P0 #1–7 | every item is a broken promise or a one-token fix; immediate trust |
| 2 (1–2 wks) | P1 #8, #9, #12, #14 + CLI #15 | visibility of *what now* — the daily-loop multiplier |
| 3 (2–3 wks) | P1 #10, #11, #13 + P2 #16, #17 | activity substrate + agent hand-off contract |
| 4 (3–6 wks) | P2 #18–21 | acceptance gates + presence + MCP → the agent-native moat |
| 5 (quarter+) | P3 by evidence | only what dogfooding screams for |

---

## 7 · One-paragraph takeaway

`ticket`'s web UI quietly became good: the TCK-0032 backlog landed (composer, palette, keyboard
layer, undo, dark mode, fixed themes admin, in-place question loop) and the audit found only
small broken promises left (esc-to-board, Enter-to-create, priority invisible on cards, filters
not in URLs). The competitive window is not polish — backlog.md is closing on the same
local-first+markdown+MCP ground — it is **workflow**: a ready-queue the agent and the human agree
on, a briefing contract for handing work to agents, priming that survives compaction, an
acceptance gate so "agent says done" becomes "human says done", and an activity stream that makes
the agent a visible citizen of the board. Those six moves, all natural extensions of the existing
links/questions/spec/mirror primitives, are what would make `ticket` the tracker agents and their
human both want to live in.
