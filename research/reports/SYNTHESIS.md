# Synthesis — the agent-native tracker landscape, refreshed (Nov 2026)

*2026-11-14 · supersedes [SYNTHESIS-2026-08.md](SYNTHESIS-2026-08.md) (the August benchmark, kept
for history). Inputs: the 12 August product reports, each refreshed in place with a "Changes since
Aug 2026" and a "Most-requested features" section; 4 new full reports ([kata](kata.md),
[kanzo](kanzo.md), [pad](pad.md), [wedow-ticket](wedow-ticket.md)); and the new-entrants scan
([NEW-ENTRANTS-2026-11.md](NEW-ENTRANTS-2026-11.md)). Numbers come from the GitHub API on
2026-11-14. Each report cites its sources and marks what was not verified.*

---

## 1 · The headline

**The field split in three directions in 90 days.** The big incumbents went *heavier*: Beads is
Dolt-only and has a commercial Team Server. Agent Kanban v2 now needs two hosted services. Or they
went *dormant*: Task Master, KaibanJS, Beans, KanBots and Cline Kanban. Meanwhile a wave of
*small single binaries with an embedded board* appeared: Kanzo (Rust, 1.2k★ in 3 weeks), kata
(Go), Pad (Go and Svelte, almost the same build as `ticket`), lific and Waymark. Trekker added a
web UI too. "One binary, local SQLite, a web board, agent tools" is now the crowded default, not
a differentiator.

What *no one else* combines is still `ticket`'s triangle. First, **state lives in the repo**: a
markdown mirror, a merge driver, union-merged history and discussion, and hash ids. Second, **a
structured agent↔human questions loop**. Third, **no daemon or account**. kata, Kanzo, Pad and
Trekker all keep state in a service or DB outside git. Backlog.md, Waymark and tbd keep it in git
but have no DB, so no atomic claims and no fast queries. The user complaints in the Beads issues
("Dolt made beads unusable", 37👍) and the Vibe Kanban issues ("bring back the simple board",
33👍) describe exactly the user `ticket` serves.

## 2 · Where `ticket` stands vs. the August roadmap

Between 2026-08-28 and 2026-11-14, `ticket` shipped about 58 feature commits. Against the August
plan:

| Aug item | Status now |
| --- | --- |
| P0 #1–7 (esc, Enter-create, priority, URL filters, empty states, counts, nits) | ✅ all shipped (TCK-0048…0054). Priority later folded into board rank (TCK-0122) |
| #8 palette as a command surface | ✅ TCK-0055, 0094, 0095 |
| #9 / #15 ready queue + blocked-by-who | ◑ `ticket next` (unblocked, unassigned, rank order), blocked badge (TCK-0093). No `ready` list or `--explain` |
| #10 activity feed | ◑ status history + timeline page + forecast (TCK-0118…0123). No general mutation feed or unread dots |
| #11 multi-select + bulk | ✅ TCK-0058 |
| #12 grouping by theme/release | ✅ TCK-0059, plus card age (TCK-0108) |
| #13 similar panel | ✅ TCK-0060, 0082, 0084 |
| #14 anchored-comment presence | ✅ TCK-0061 |
| #16 priming that survives compaction | ◑ `skill install` writes a managed AGENTS.md block. No `prime` / SessionStart re-fire |
| #17 per-task briefing | ✅ `ticket task <ID> brief` (TCK-0064) |
| #18 acceptance criteria + review gate | ❌ |
| #19 agent presence & identity | ◑ actor identity + atomic claim + stale-write check (TCK-0137). No "working since" on the card face |
| #20 MCP server | ❌ (see §5: the field now argues *against* rushing this) |
| #21 human-approval gate deps | ❌ (questions cover part of it) |
| P3 #24 sub-issues/epics rollup | ✅ parent tickets (TCK-0116) |
| *not on the Aug list* | ✅ hash ids + merge driver + union logs (TCK-0128…0135), work plan with claimable streams (TCK-0138), assets (TCK-0086…0088), mobile (TCK-0078), history/forecast |

The visibility and polish layer is done. What's left is the **agent-workflow layer**: ready/explain,
acceptance, priming, presence. Those are now the most contested ground.

## 3 · The landscape, re-clustered

| Product | ★ Nov (Aug) | Health | One-line change since Aug |
| --- | --- | --- | --- |
| **Beads** | 28.7k (26.7k) | very active, no longer Yegge-led | Dolt-only (SQLite/PG/MySQL removed); `bd serve` HTTP API; claims with expiry + heartbeat; conditional updates (exit 13); `--brief` output ~93% smaller; commercial Team Server |
| **Backlog.md** | 7.4k (6.6k) | active, one maintainer | one shared dependency/readiness engine across all views; `--json --watch`; paging; archive redesign keeps ids; npm ~139k/month |
| **Vibe Kanban** | 28.7k (27.9k) | revived upstream, no fork took over | board replaced by an export-only page; workspaces/agents only; ACP agent registry on main |
| **Claude Task Master** | 28.4k (28.0k) | **dormant** (last push 04-28) | nothing merged; open security reports unanswered; npm −29% |
| **Trekker** | 88 (75) | release burst in Oct | `trekker serve` web UI (live, 10k-ticket target); **dropped MCP** for CLI-driven plugins; TaskCompleted gate hook |
| **Linear** | — | — | event-triggered agent Loops; coding sessions with live diffs; spend controls; Priority inbox; durable readable ids "for agent workflows" |
| **Agent Kanban** | 504 (456) | v2 rewrite, unreleased | needs Realmroot + Enbor (hosted); Ed25519/daemon gone; self-review ban; idempotency keys |
| **KanBots** | 622 (599) | dormant | not on npm; Cloud sign-up broken |
| **Cline Kanban** | 1.4k (1.3k) | maintenance | lost-write-on-conflict bug; 110 open PRs |
| **KaibanJS** | 1.5k | dormant since May | — |
| **PlanDB** | 112 (101) | slow | self-filed readiness/race bugs (#16–18) |
| **Beans** | 965 (908) | stalled since April | full index rebuild per search; duplicate ids accepted |
| **kata** (new) | 520 | very active, 29 releases | **most direct new competitor**: claim → work → close-with-evidence, CLI + TUI + web, idempotent create, beads importer; state in a local service |
| **Kanzo** (new) | 1.2k in 3 wks | very active | 4.7 MB Rust board + MCP; resume-session comment on review; Human flag fences tasks from agents; publishes token cost |
| **Pad** (new) | 207 | very active, 64 releases | same build as ticket (Go binary, embedded Svelte, SQLite, skill) grown into a PM suite + paid cloud; budgeted brief with `omitted:` list |
| **wedow/ticket `tk`** (new to us) | 931 | quiet since March | Bash beads-replacement **that installs a binary named `ticket`** (see §6) |
| lific, Waymark, tbd, Kander, It's a Plan | 92–2.3k | — | see NEW-ENTRANTS: lific's `get_briefing(since="last")`; Waymark's freshness/completeness flags on every reply; tbd's beads-on-a-git-branch |
| Spec Kit / OpenSpec | 150k / 75k | active | the "no tracker, just a spec checklist" alternative: tasks as checkboxes in a spec folder |

## 4 · What users ask for (GitHub issues, all products)

One caveat up front: 👍 counts are low everywhere outside the big three (Beads, Task Master,
Vibe Kanban). Across all the trackers, the requests cluster into seven themes, strongest first:

1. **Lighter, simpler, local.** Beads #2573 "Dolt made beads unusable" (37), #1856 install broken
   (15), #2938 "feels painful" (10), and "keep SQLite" (#1835, 5, not planned). Vibe Kanban: bring
   back the old UI (33), personal board with the legacy UX (15), keep the board (15), self-host
   after shutdown (14). → *`ticket`'s exact pitch; nobody large is serving it now.*
2. **Use the agent I already pay for; the tracker shouldn't call LLMs.** Task Master #366 "pure
   MCP for $0" (35), #79 model management (36), and provider and editor reach (#865, #637, #894,
   #1089). → `ticket` already works this way. Say so in the docs.
3. **Multi-agent coordination: claims, leases, races.** Backlog.md #937 atomic claims, #1063
   git-stored claims (most discussed); Beads #5681 configurable claim expiry; Cline lost-write #674;
   PlanDB race #18. → `ticket` has an atomic claim and stale-write checks. **Leases (expiry +
   heartbeat) are the missing piece.**
4. **Readiness that's correct.** "All blockers done" (AND) dependencies and a work-in-progress cap
   (Cline), readiness gating bugs (PlanDB #17), one shared readiness engine (Backlog.md v1.51),
   auto-dispatch (KanBots PRs). → `ticket next` exists; a `ready` list with explain is the gap.
5. **Coverage of more agents and harnesses.** Codex hook (Beads #3924), OpenCode (#1321), Kiro,
   arbitrary ACP client (Vibe Kanban), Zed/Cursor/Gemini/Qwen (Task Master).
6. **Cross-repo / multi-project views.** Backlog.md #1069, Cline multi-repo (5), Trekker #3
   merge across branches/worktrees. → `ticket`'s registry is already the substrate.
7. **Keep old work visible but out of the way.** Backlog.md #825 search archived (5, top ask);
   Beans #41 hide closed (9, top ask); Beans #73.

Agent-builder asks on Linear's MCP point the same way: batch create (#1087), read/write manual
order (#1113), honest `destructiveHint` (#1327), a real CLI (#1335).

## 5 · Lessons the field taught in 90 days

- **MCP is not the moat; the CLI plus instructions is.** Trekker *removed* MCP in favour of
  CLI-driven plugins, Linear's users ask for a CLI, It's a Plan's top issue asks for "a CLI
  alongside MCP", and Task Master's MCP has open security reports. The August P2 #20 (MCP server)
  drops to P3. If it ships, copy kata's progressive tool catalog and Linear's honest
  read/create/destructive flags.
- **Token cost is now a feature.** Beads' `--brief` mode (~93% smaller), Pad's budgeted brief with
  an explicit `omitted:` list, Kanzo publishing its token cost, Waymark's freshness/completeness
  flag on every reply. `ticket`'s markdown-by-default output is already lean. Making it *budgeted
  and honest about what it left out* is cheap. It's a contract change: goldens + `MD_FMT_VERSION`.
- **Heavy migrations hurt.** Beads' one-way Dolt migration and a cleanup job that deleted 48 open
  issues (#6301) are this quarter's cautionary tales. `ticket`'s re-runnable `migrate ids` and its
  aliases are the right shape. Keep migrations re-runnable and keep tombstones over purges.
- **Close as a claim.** kata and Pad treat "done" as an *assertion with evidence*: a test command,
  a commit, a message. That is the August acceptance-gate idea (#18), but smaller and more
  agent-native.

## 6 · Positioning note: personal tool, not a product

`ticket` has no goal of going public. The landscape has hundreds of similar tools, so "competitor"
in this research means *a source of ideas*, not a market threat. The name collision with
`wedow/ticket` (931★, which also installs a `ticket` binary via Homebrew/AUR) is therefore a
non-issue: decided 2026-11-14, keep the name. Read the "defensible ground" language below as
"what fits how this tool is actually used".

## 7 · Updated roadmap (delta on the August list)

Effort tags as before: [T] ≤1 day · [M] a few days · [L] 1–2 weeks.

### Now — the agent-workflow core (cheap, contested, evidence-backed)
1. **[M] `ticket ready [--explain]`.** The list form of `next`: open, all blockers done (AND
   semantics), unassigned or lease-expired, in rank order. `--explain` names what blocks each
   deferred ticket. Run it through **the same readiness function** as `next`, the board badge
   and `plan` (Backlog.md's v1.51 lesson; PlanDB's bugs are the test checklist). Theme 4.
2. **[M] Claim leases.** `claim --ttl`, `heartbeat`, `reclaim`; expiry shown on the card. Keep the
   existing conflict exit code distinct for a lost race (Beads' exit 13 pattern). Theme 3.
3. **[T] Idempotent create.** `task new --key <k>` returns the existing id on retry (kata, Agent
   Kanban). It stops duplicate tickets from agent retries.
4. **[M] Close with evidence.** `move done --evidence "<msg>" [--test <cmd>] [--commit <sha>]`,
   recorded in history, shown on the detail page and in `brief`. It's the small, agent-native
   version of the acceptance gate (kata, Pad). The full checklist gate stays at #9.
5. **[T] Human-only fence.** A flag that keeps a ticket out of `next`, `ready` and `plan` (Kanzo's
   Human flag). It covers most of the August "human-approval gate deps" (#21).

### Next — context quality and hand-off
6. **[M] Budgeted `brief`.** `--budget <tokens>` with an explicit `omitted:` list, plus a
   `--since last` mode that shows what changed since the agent's last brief (Pad, lific). A
   golden/`MD_FMT_VERSION` co-change.
7. **[M] `ticket prime` + SessionStart re-fire.** One canonical contract body rendered into the
   AGENTS.md managed block, the hook output and `prime` itself, so they can't drift (kata). It
   carries over August #16.
8. **[T] Resume-session hand-off.** When an agent asks a question or moves a ticket to review, it
   records how to resume its session, shown as a copy button (Kanzo).
9. **[L] Acceptance checklist gate.** August #18, now sitting on top of #4.

### Later — reach and visibility
10. **[M] Agent presence on the card.** "working since" from claim/heartbeat (#2 makes it nearly
    free) and a mutation activity feed with unread dots (rest of August #10).
11. **[M] Cross-project views.** A registry-wide `ready` / questions inbox / search (theme 6).
12. **[T] Archive-aware search.** Closed tickets stay searchable in the UI but hidden by default
    (theme 7).
13. **[M] Importers** from task-master and beads (~59k monthly task-master users with no
    maintainer; kata already ships a beads importer).
14. **[M] Notification hook on `question add`.** Run a configured command (Slack, Telegram) on
    store events, the local answer to Linear's event-triggered Loops (Cline #669).
15. **[P3] MCP server**, only after #1–#7, with a progressive catalog and honest tool flags.

### Unchanged non-goals
No multi-user, RBAC or hosted service; no storage switch away from SQLite plus the mirror; no
execution engine or worktree orchestration (Vibe Kanban, Kander and KanBots occupy it, and the
churn there shows its cost); no CLI-tree bloat. New verbs go under existing nouns, and frozen
contracts move only with their co-change rituals.

## 8 · One-paragraph takeaway

Three months ago the risk was polish; `ticket` closed that gap. Now the risk is that "single
binary + embedded board + agent tools" is commodity: Kanzo got 1.2k★ in three weeks with it. The
defensible ground is what the others gave up or never had. Git-native state that branches,
diffs and merges with the code. A real questions loop. Coordination that's correct (shared
readiness, leases, idempotent create). Context that's budgeted and honest. The users leaving
Beads' Dolt and Vibe Kanban's removed board want exactly that. Ship the five "Now" items and keep
MCP behind the CLI.
