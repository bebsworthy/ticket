# backlog.md — research report

- **Status line**: https://github.com/MrLesk/Backlog.md · MIT · TypeScript on **Bun** (1.4.4 as of v1.55.3), compiled to a single self-contained binary per platform (npm `backlog.md` **v1.55.3**, 2026-10-23, with per-OS optionalDependencies; also brew, nix flake) · **7,382 stars, 488 forks, 79 open issues + 23 open PRs** (GitHub `open_issues_count` = 102) as of 2026-11-14 (Aug 2026: 6,560 stars, 394 forks, 48 open issues — whether the Aug figure included PRs is unverified); **last commit 2026-11-11 — still shipping several times a week** (138,590 npm downloads 2026-10-15→2026-11-13, up from ~52.1k/month in Aug) · install: `npm i -g backlog.md` / `brew install backlog-md` / `nix run github:MrLesk/Backlog.md` · *verified 2026-11-14 via `gh api` and the npm downloads API.*

## What it is

Backlog.md is a **git-native, markdown-native task manager and kanban visualizer** for any git repo. Every task is one plain `.md` file inside the repo (`backlog/tasks/`), so the task list version-controls, branches, diffs, and reviews like code. Its thesis (README "Why Backlog.md in the AI era" + `MANIFESTO.md`): agents write plausible code faster than humans can review it, so the bottleneck is **attention** — the tool structures work so a human reviews a screenful of specs/acceptance criteria **before** code exists, via **three checkpoints**: review the spec → review the plan → review the code, with "one task = one context window = one PR."

It is dogfooded hard: the repo's own `backlog/tasks/` holds 172 active task files plus 50 in `backlog/archive/tasks/` as of 2026-11-11 (IDs now reach BACK-800; Aug: 162 files up to BACK-639), and the README claims nearly all of Backlog.md's code is written by agents working through Backlog.md itself. Unlike Task Master, there is **no AI inside the tool** — no API keys, no LLM calls; it is the *substrate* agents operate on through CLI/MCP.

## Data model & core concepts

- **One file per task**: `backlog/tasks/"<ID> - <Kebab-Title>.md"` (e.g. `back-222.1 - Show-parent-and-subtask-hierarchy-in-the-web-task-details-modal.md`).
- **YAML frontmatter** (verified from the dogfood file above): `id: BACK-222.1` (dotted IDs = subtasks via `parent_task_id`), `title`, `status` (project-configurable statuses; terminal statuses drive completion), `assignee` (array, e.g. `['@codex']` — agents claim work by self-assigning), `created_date`/`updated_date`, `labels`, `dependencies` (list of task IDs), `parent_task_id`, `ordinal` (manual ordering for board columns), plus optional milestone/due-date/priority/type fields.
- **Structured body sections fenced by HTML-comment sentinels** so the parser is robust yet the file stays readable on GitHub: `<!-- SECTION:DESCRIPTION:BEGIN/END -->`, acceptance criteria `<!-- AC:BEGIN --> - [x] #1 … <!-- AC:END -->` (checkbox list, per-item IDs), `<!-- DOD:BEGIN/END -->` (Definition of Done checklist), `<!-- SECTION:PLAN:BEGIN/END -->` (implementation plan), `<!-- SECTION:NOTES:BEGIN/END -->`, `<!-- SECTION:FINAL_SUMMARY:BEGIN/END -->`. The three review checkpoints map exactly to Plan / Notes / Final Summary sections.
- **ID scheme**: configurable prefix (default `task`, this repo uses `BACK-`), sequential allocation by the CLI allocator under a **file lock** (`proper-lockfile`, `src/file-system/operations.ts`); `zeroPaddedIds` config; drafts get a hardwired `DRAFT-` prefix (since v1.51 `init` reserves the draft/doc/decision prefixes so a task prefix cannot collide); the AGENTS.md forbids manually picking/reserving IDs. Duplicate-ID detection + repair exists (`duplicate-task-repair.ts`, `DuplicateIdRepairModal.tsx`).
- **Artifacts beyond tasks**: `doc` (docs as `doc-NNN`), `decision` (ADR-like, `decision-NNN`), `milestone`, `draft` (quarantined ideas, `draft create` → `promote`/`demote`), an `archive/tasks` directory (v1.54 replaced the old `completed` folder; archived tasks keep their ID and links, are read-only, and can be restored or deleted); tasks can auto-link to docs/decisions with backlinks (BACK-239).
- **Config**: `backlog/config.json` — statuses, labels, priorities, types, milestones, definitionOfDone defaults, dateFormat, defaultPort, autoCommit, remoteOperations, zeroPaddedIds, checkActiveBranches/activeBranchDays (`CONFIG_AVAILABLE_KEYS` in `src/cli.ts`).
- **Cross-branch state resolution** (`src/core/cross-branch-tasks.ts`): scans task directories across git branches to find each task's latest state (task→draft→archived→completed transitions that happened on other branches), with recency windowing — this is how a git-native store avoids "which branch is the truth?" drift.
- **Markdown is the source of truth; agents must not hand-edit it** — instructions say to use CLI/MCP "so metadata, file names, relationships, and history stay consistent."

## Human UX — features & delight

- **Terminal kanban**: `backlog board` renders a live board in the shell (interactive TUI in `src/ui/`: view switcher, filter popup, help popup, milestone swimlanes per BACK-24.02, status icons, task viewer with search); `backlog board export` writes a shareable markdown report.
- **Local web UI**: `backlog browser` serves a kanban at `http://127.0.0.1:6420` (hard-bound to 127.0.0.1 — `BROWSER_HOST` in `src/server/index.ts`; never exposed to the network). Features: drag-and-drop between columns, task create/edit forms, interactive acceptance-criteria checklist editor, dependency and label chip inputs, fuzzy search, milestone pages, statistics page, mermaid rendering in markdown, drafts list, mobile-responsive, live updates pushed over a WebSocket (`Bun.serve` `websocket` handler + content-store subscription). "Limits" are deliberate: single project, localhost-only, no auth (loopback trust), no hosted sync.
- **`backlog overview`** — statistics dashboard (counts by status/label/priority).
- (Since v1.51) dependency graph (direct + transitive, both directions) in every task detail surface; due dates on tasks/milestones; multi-select bulk moves on web board and TUI; AC progress rings on board cards/lists; `project` attribute for monorepos. See the Changes section below.
- `doctor` (repo health: duplicate IDs, config drift) and `cleanup` commands.
- VS Code extension ecosystem (`vscode-backlog-md`: issues panel, kanban, editing).
- The workflow copy is unusually good: every new task gets the project's Definition of Done checklist pre-filled; completed tasks remain in git as "a permanent record of what was attempted and why, legible to you, your team, and the next agent."

## Agent / AI integration (MCP tools by name from source)

MCP server: `backlog mcp start` (stdio; official one-liners for Claude Code, Codex, Gemini CLI, Kiro). Complete tool list from `src/mcp/tools/*/index.ts`:

- **Tasks**: `task_create`, `task_list`, `task_search`, `task_edit`, `task_view`, `task_archive`, `task_restore`, `task_delete` (`task_complete` **removed in v1.54**)
- **Milestones**: `milestone_list`, `milestone_add`, `milestone_rename`, `milestone_remove`, `milestone_archive`
- **Documents**: `document_list`, `document_view`, `document_create`, `document_update`, `document_search`, `document_archive`, `document_restore`, `document_delete` (archive/restore/delete added v1.54)
- **Definition of Done**: `definition_of_done_defaults_get`, `definition_of_done_defaults_upsert`
- **Workflow**: `get_backlog_instructions` (plus MCP **resources** `backlog://workflow/overview|task-creation|task-execution|task-finalization`)

Two distinctive mechanisms:

1. **CLI-first agent integration**: `backlog init`'s wizard prefers generating a short instruction file that tells agents to run `backlog instructions overview` (**once per conversation** since v1.51/#974; in Aug it said before every request), and `backlog instructions task-creation|task-execution|task-finalization` before the corresponding phase (`src/guidelines/cli-instructions/*.md`). Guides encode house rules: search before creating, self-assign with `-a @your-name`, write the plan into the task before coding, verify AC before terminal status, write a final summary. Machine-readable output via `--plain` / `--json` (never both).
2. **`backlog agents --update-instructions`**: interactively writes a *managed* "nudge" block into CLAUDE.md, AGENTS.md, GEMINI.md, or .github/copilot-instructions.md, preserving everything outside the managed block (`src/cli.ts` ~4592, `src/guidelines/mcp/agent-nudge.md`). The nudge itself tells agents to prefer the `backlog://workflow/overview` MCP resource, falling back to `get_backlog_instructions`.

## Ops & architecture notes

- Bun + TypeScript, compiled per-platform (`bun build --compile`) — the distribution model `ticket` shares: one binary, no runtime deps; npm package wraps the binaries via optionalDependencies.
- Server is embedded Bun.serve with a WebSocket channel fed by a `ContentStore` subscriber (`src/server/index.ts`) — file changes push to open browser sessions; CLI edits and web edits converge on the same markdown.
- Git is optional (`init --no-git`); when present, optional autoCommit, remote-operation modes, and cross-branch scanning (`checkActiveBranches`, `activeBranchDays`) bound the cost of branch sweeps.
- Local-first, zero telemetry, zero accounts; everything inspectable with `cat`/`grep`.
- Process discipline: `MANIFESTO.md` as a product "constitution" agents must read first and may not silently violate — an unusual, effective governance artifact for an agent-built project.

## Ideas worth stealing for `ticket` (ranked 1–10 each; what + why for a local-first single-binary tracker with embedded web UI)

1. **Acceptance criteria as a structured, per-item-ID checklist on the task** (`<!-- AC:BEGIN --> - [ ] #1 …`), with completion progress surfaced in CLI/web and referenced in status transitions. It converts "done?" from vibes into checkable claims, and it is the core of backlog.md's review value. For `ticket`: store in task markdown mirror with sentinel fences so GitHub renders it natively. **[moderate]**
2. **Definition of Done defaults**: a project-level reusable checklist auto-appended to every new task (`definition_of_done_defaults_*`). Trivial data model, outsized effect on agent output consistency — agents demonstrably obey pre-filled checkboxes more than prose instructions. **[trivial]**
3. **Task lifecycle sections: Plan / Implementation Notes / Final Summary** with the human-approves-plan gate between "plan written" and "code written". `ticket` already has comments/questions; promoting three named sections (reviewable in the web UI, diffable in the mirror) gives the agent a scripted place to be legible. **[moderate]**
4. **`ticket instructions` self-documenting agent guides + managed AGENTS.md nudge** (`backlog instructions …`, `backlog agents --update-instructions`): a command that emits phase-specific procedure docs and one that installs a managed instruction block into CLAUDE.md/AGENTS.md, preserving user content. Cheap, high-leverage; directly improves how any agent drives `ticket`. **[trivial]**
5. **Cross-branch task-state resolution over the git mirror**: scan the mirror across branches to report "this task moved to done on branch X" instead of colliding. `ticket`'s markdown mirror makes this genuinely cheap (grep + mtimes), and it neutralizes the classic parallel-agents-on-branches conflict. **[moderate]**
6. **Draft → promote workflow** for agent-proposed tasks: agents draft (`DRAFT-` ids, separate directory), humans promote into the numbered backlog. A quarantine lane that keeps auto-generated tasks from polluting the real board — matches `ticket`'s question-inbox philosophy. **[moderate]**
7. **ID allocator with prefix + zero-padding config and file-lock allocation**, and a hard rule (enforced by tooling) against hand-assigning IDs; plus `doctor`-style duplicate-ID detection/repair. `ticket` has SQLite authority already, but the *configurable prefix* (project code in every ID, e.g. TCK-) and duplicate repair are nice. **[trivial]**
8. **`overview` statistics command** (counts by status/label/priority as a one-screen dashboard, CLI + web stats page). Small, delightful, zero risk. **[trivial]**
9. **Terminal kanban board** (`backlog board`) — live interactive board in the shell with filters and swimlanes. High delight factor for a CLI-first tool, and a differentiator the embedded web UI doesn't cover offline; but significant engineering for `ticket`'s Rust CLI. **[hard]**
10. **Decisions & docs as first-class sibling artifact types with task backlinks** (`decision create`, `doc create`, auto-linking). `ticket` has docs/adr conventions but not as queryable objects; linking tasks ↔ decisions in the store (and mirror) makes "why" navigable from "what". **[moderate]**

## Changes since Aug 2026 (refreshed 2026-11-14)

Eight releases since the Aug snapshot (v1.50.1): v1.51.0 (09-02), v1.52.0 (09-12), v1.53.0 (09-24), v1.54.0 (10-16), v1.55.0 (10-20), v1.55.1–.3 (10-21→10-23, security/cert hotfixes). Release cadence slowed from near-daily to every 1–3 weeks, but main still gets commits (18 since v1.55.3, latest 2026-11-11). 122 issues opened and 75 closed, 105 PRs merged since 2026-08-28 (GitHub search counts). Source: `gh release view`, https://github.com/MrLesk/Backlog.md/releases.

- **v1.51 — the big feature drop** (https://github.com/MrLesk/Backlog.md/releases/tag/v1.51.0): dependency graph (direct + transitive, both directions) computed once in core and rendered in CLI/`--plain`/`--json`/TUI/web/MCP; missing refs, ambiguous IDs and cycles shown, self-deps and cycles rejected on write; **readiness computed once in core** (`--ready`, MCP `ready`, web badge agree; `isReady` in JSON); **due dates** (calendar day, no TZ) on tasks and milestones; multi-select bulk status moves (web drag, TUI `M`); AC progress in TUI/web/JSON/MCP lists; editable drafts; milestone swimlanes; `project` field for monorepo backlogs; multi-status filters; "modified files" on tasks. Agent guidance now asks for *why* a task exists, and agents read the overview **once per conversation** (#974, #989).
- **v1.52–1.53 — streaming + paging for agents**: `backlog task list --json --watch` emits the full list, then full replacements on change (unchanged results suppressed, no snapshot queue); `--max-count`/`--skip`/`--count` with `total`/`nextSkip` in JSON. Idle watch CPU fixed (~36% → <1% on ~650 files).
- **v1.54 — breaking lifecycle redesign** (https://github.com/MrLesk/Backlog.md/releases/tag/v1.54.0): **`task complete` / MCP `task_complete` removed**; archive now keeps ID, dependencies and references (read-only), with new `task restore` and `task delete` (delete requires archive first, no confirmation prompt); `completed/` folder replaced by `archive/tasks` (`doctor --fix` migrates). Archive/restore/delete for docs and decisions; `--add-doc/--remove-doc`; `decision edit -s`. Deterministic ordering (ordinal → priority → ID) across CLI/JSON/MCP/TUI. Many "fail closed" changes: non-interactive `init`/`cleanup` exit non-zero, malformed dependency/checklist edits rejected before writing, ambiguous legacy section boundaries refused. Bun 1.4.3, bytecode executables. README adds an optional **Groma.md** integration (C4 architecture map that pins Backlog tasks to components; separate install — whether it is by the same author is unverified).
- **v1.55.x**: versioned `draft list --json`; unknown YAML frontmatter preserved on edit; explicit-UTC timestamps; `doctor --fix` repairs duplicate IDs; npm launcher forwards SIGTERM/HUP/QUIT. v1.55.1–.3 are supply-chain/cert hardening (pinned CA trust for git HTTPS and Nix downloads, briefly breaking HTTPS proxies in .2, restored in .3).
- **Unreleased on main** (after v1.55.3, from commit log): decisions get marked sections, locking, `superseded_by`/`updated_date`, and full CLI section flags (closes #920); direct dependencies in compact JSON (BACK-792, partly addressing #1035); AC line breaks rejected; cross-branch "most-progressed status" resolution fixed (BACK-798); a reproduced Linux memory-growth / closed-pipe hang in the published binary (BACK-797/799).
- **Deprecations/removals**: `task complete`/`task_complete`; the `completed/` directory flow; implicit non-interactive defaults in `init`/`cleanup`.
- **Health**: +822 stars and +94 forks in ~11 weeks; npm downloads ~2.7× (138.6k in the last 30 days). Open issue count roughly doubled (48 → 79 issues + 23 PRs), consistent with more users and an influx of agent-written issues/PRs (e.g. #937's body opens with "Alex's Agent:"; how common that is was not measured). Still effectively a single-maintainer project with a steady trickle of first-time contributors (5 new in v1.51). Discussions are disabled. No sign of stagnation.

## Most-requested features (GitHub issues)

Reaction counts are low across the repo (the all-time top issue has 6 👍), so comment counts are included as a second signal. Source: `gh api search/issues?q=repo:MrLesk/Backlog.md+is:issue+sort:reactions-+1-desc` and `sort:comments-desc`, queried 2026-11-14.

| # | 👍 | 💬 | Ask | Status |
|---|---|---|---|---|
| [#825](https://github.com/MrLesk/Backlog.md/issues/825) | 5 | 2 | Web UI: make completed/archived tasks searchable and filterable | Open (v1.54 makes archived tasks viewable read-only; issue not closed) |
| [#1069](https://github.com/MrLesk/Backlog.md/issues/1069) | 4 | 2 | Cross-repository workspace view (list/search across many repos' backlogs, optional aggregated board) | Open, filed 2026-10-09 |
| [#642](https://github.com/MrLesk/Backlog.md/issues/642) | 3 | 6 | Multiple task-ID prefixes per project (per-epic/feature namespaces) | Open |
| [#920](https://github.com/MrLesk/Backlog.md/issues/920) | 3 | 2 | CLI args on `decision create` so agents can fully specify ADRs | Closed 2026-11-09 (BACK-734..739 on main, unreleased) |
| [#937](https://github.com/MrLesk/Backlog.md/issues/937) | 2 | 2 | Git-backed atomic task coordination (claims) so two agents can't start the same task | Open (tracked as BACK-639) |
| [#1026](https://github.com/MrLesk/Backlog.md/issues/1026) | 2 | 1 | Render PlantUML in browser Markdown | Open |
| [#997](https://github.com/MrLesk/Backlog.md/issues/997) | 2 | 6 | Bug: `task create` reused an ID held by an archived task | Closed 2026-11-09 (v1.54 archive keeps IDs reserved) |
| [#1063](https://github.com/MrLesk/Backlog.md/issues/1063) | 0 | 7 | Task claims stored in git — community fork offered upstream | Open (most-discussed open issue) |
| [#1046](https://github.com/MrLesk/Backlog.md/issues/1046) | 1 | 2 | Configurable colors for custom statuses/priorities | Open |
| [#1057](https://github.com/MrLesk/Backlog.md/issues/1057) | 1 | 2 | Add comments from the TUI | Open |
| [#1034](https://github.com/MrLesk/Backlog.md/issues/1034) | 0 | 2 | MCP server rooted at main checkout breaks git-worktree isolation | Open |
| [#1117](https://github.com/MrLesk/Backlog.md/issues/1117) / [#1013](https://github.com/MrLesk/Backlog.md/issues/1013) | 0 | 2 each | `epic` task type / flat (non-dotted) subtask IDs | Open |

Historic top items (all closed): disable auto-commit (#160/#164, 6 👍 each, 2025), custom backlog dir + multiple backlogs (#334, 5 👍), lifecycle hook system (#456, 4 👍), GitHub Projects integration (#231, 4 👍, closed without shipping — unverified whether declined).

**Themes**
1. **Multi-agent coordination** — claims/locks (#937, #1063), worktree-correct MCP rooting (#1034). The hottest open area by discussion; the maintainer has not shipped a claim primitive yet.
2. **Scale & namespacing** — cross-repo workspace (#1069), multiple prefixes (#642), epics (#1117), flat subtask IDs (#1013). Users are outgrowing one-backlog-per-repo.
3. **History visibility** — find/filter archived work in the web UI (#825).
4. **Web/TUI polish** — PlantUML (#1026), image attachments (#691), status colors (#1046), TUI comments (#1057).
5. **Machine-readable completeness for agents** — dependencies/content version in JSON (#1035, partly done), decision fields via CLI (#920, done).

## Implications for ticket (delta, 2026-11-14)

- **Claims/atomic coordination is the open gap in Backlog.md and the top discussion topic.** A git-only store can't do atomic claims; `ticket`'s per-project SQLite can. A first-class `claim`/lease (with expiry, surfaced in the mirror) is a cheap, defensible differentiator — and worktree-correct project resolution (cf. #1034) should be tested explicitly.
- **Backlog.md converged on "compute once in core, render everywhere"** (dependency graph, readiness, ordering) and on an agent-friendly read API (`--json --watch` full-replacement streams, `--max-count/--skip/--count` with `total/nextSkip`). `ticket` should match on readiness/blocked computation and paging in `--json`, and consider a watch stream as a lighter alternative to polling the server.
- **Archive semantics hardened: archive keeps IDs and links, read-only, restore/delete; no separate "complete".** That validates `ticket`'s hash-ID approach (no ID reuse) and suggests archived tasks must stay searchable in the web UI (#825 is their top 👍 ask). Cross-project views (#1069) are a natural fit for `ticket`'s project registry.
- Unchanged from Aug: AC/DoD checklists, plan/notes/summary sections and managed AGENTS.md nudges remain the ideas most worth stealing. Note the "once per conversation" guidance change — "before every request" was too noisy for agents.

## Sources (URLs + local cloned file paths you verified)

- https://github.com/MrLesk/Backlog.md (clone: `/Users/boyd/wip/ticket/research/backlog-md`, Aug HEAD 40482ca 2026-08-26; refreshed shallow clone HEAD 52b4ea3 2026-11-11)
- https://api.github.com/repos/MrLesk/backlog.md (stars/license/pushed_at), https://api.npmjs.org/downloads/point/last-month/backlog.md
- `README.md` (positioning, three checkpoints, web UI features, MCP client guides), `MANIFESTO.md` (core loop, source of truth), `AGENTS.md` (agent rules, `backlog instructions` mandate)
- `backlog/tasks/back-222.1 - Show-parent-and-subtask-hierarchy-in-the-web-task-details-modal.md` (canonical task file format: frontmatter, AC/DOD/PLAN/NOTES/FINAL_SUMMARY sentinels); `backlog/tasks/` (162 dogfood tasks)
- `src/mcp/tools/{tasks,documents,milestones,definition-of-done}/index.ts`, `src/mcp/tools/workflow/index.ts` (MCP tool names)
- `src/cli.ts` (command tree: task/draft/milestone/board/doc/decision/agents/config/browser/overview; `CONFIG_AVAILABLE_KEYS`), `src/server/index.ts` (127.0.0.1 bind, routes, websocket)
- `src/guidelines/cli-instructions/overview.md`, `src/guidelines/mcp/agent-nudge.md` (agent integration mechanics)
- `src/core/cross-branch-tasks.ts`, `src/core/{statistics,duplicate-task-repair}.ts`, `src/file-system/operations.ts` (locking), `src/utils/prefix-config.ts` (ID scheme)
- `src/ui/` (TUI board components), `src/web/components/` (web UI surface)
- Refresh 2026-11-14: https://github.com/MrLesk/Backlog.md/releases (v1.51.0–v1.55.3 notes), `gh api repos/MrLesk/Backlog.md`, `gh api search/issues` (reaction/comment sorts, created/closed/merged since 2026-08-28), `gh api repos/MrLesk/Backlog.md/commits?since=2026-10-23`, https://api.npmjs.org/downloads/point/last-month/backlog.md, clone `src/mcp/tools/*` (MCP tool names), `README.md` (Groma.md section), `src/guidelines/mcp/agent-nudge.md`
