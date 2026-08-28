# backlog.md — research report

- **Status line**: https://github.com/MrLesk/Backlog.md · MIT · TypeScript on **Bun**, compiled to a single self-contained binary per platform (npm `backlog.md` v1.50.1 with per-OS optionalDependencies; also brew, nix flake) · 6,560 stars, 394 forks, 48 open issues as of Aug 2026; **last commit 2026-08-26 — shipping daily** (~52.1k npm downloads/month) · install: `npm i -g backlog.md` / `brew install backlog-md` / `nix run github:MrLesk/Backlog.md`.

## What it is

Backlog.md is a **git-native, markdown-native task manager and kanban visualizer** for any git repo. Every task is one plain `.md` file inside the repo (`backlog/tasks/`), so the task list version-controls, branches, diffs, and reviews like code. Its thesis (README "Why Backlog.md in the AI era" + `MANIFESTO.md`): agents write plausible code faster than humans can review it, so the bottleneck is **attention** — the tool structures work so a human reviews a screenful of specs/acceptance criteria **before** code exists, via **three checkpoints**: review the spec → review the plan → review the code, with "one task = one context window = one PR."

It is dogfooded hard: the repo's own `backlog/tasks/` holds 162 real task files (BACK-24 → BACK-639), and the README claims nearly all of Backlog.md's code is written by agents working through Backlog.md itself. Unlike Task Master, there is **no AI inside the tool** — no API keys, no LLM calls; it is the *substrate* agents operate on through CLI/MCP.

## Data model & core concepts

- **One file per task**: `backlog/tasks/"<ID> - <Kebab-Title>.md"` (e.g. `back-222.1 - Show-parent-and-subtask-hierarchy-in-the-web-task-details-modal.md`).
- **YAML frontmatter** (verified from the dogfood file above): `id: BACK-222.1` (dotted IDs = subtasks via `parent_task_id`), `title`, `status` (project-configurable statuses; terminal statuses drive completion), `assignee` (array, e.g. `['@codex']` — agents claim work by self-assigning), `created_date`/`updated_date`, `labels`, `dependencies` (list of task IDs), `parent_task_id`, `ordinal` (manual ordering for board columns), plus optional milestone/due-date/priority/type fields.
- **Structured body sections fenced by HTML-comment sentinels** so the parser is robust yet the file stays readable on GitHub: `<!-- SECTION:DESCRIPTION:BEGIN/END -->`, acceptance criteria `<!-- AC:BEGIN --> - [x] #1 … <!-- AC:END -->` (checkbox list, per-item IDs), `<!-- DOD:BEGIN/END -->` (Definition of Done checklist), `<!-- SECTION:PLAN:BEGIN/END -->` (implementation plan), `<!-- SECTION:NOTES:BEGIN/END -->`, `<!-- SECTION:FINAL_SUMMARY:BEGIN/END -->`. The three review checkpoints map exactly to Plan / Notes / Final Summary sections.
- **ID scheme**: configurable prefix (default `task`, this repo uses `BACK-`), sequential allocation by the CLI allocator under a **file lock** (`proper-lockfile`, `src/file-system/operations.ts`); `zeroPaddedIds` config; drafts get a hardwired `DRAFT-` prefix; the AGENTS.md forbids manually picking/reserving IDs. Duplicate-ID detection + repair exists (`duplicate-task-repair.ts`, `DuplicateIdRepairModal.tsx`).
- **Artifacts beyond tasks**: `doc` (docs as `doc-NNN`), `decision` (ADR-like, `decision-NNN`), `milestone`, `draft` (quarantined ideas, `draft create` → `promote`/`demote`), archived/completed directories; tasks can auto-link to docs/decisions with backlinks (BACK-239).
- **Config**: `backlog/config.json` — statuses, labels, priorities, types, milestones, definitionOfDone defaults, dateFormat, defaultPort, autoCommit, remoteOperations, zeroPaddedIds, checkActiveBranches/activeBranchDays (`CONFIG_AVAILABLE_KEYS` in `src/cli.ts`).
- **Cross-branch state resolution** (`src/core/cross-branch-tasks.ts`): scans task directories across git branches to find each task's latest state (task→draft→archived→completed transitions that happened on other branches), with recency windowing — this is how a git-native store avoids "which branch is the truth?" drift.
- **Markdown is the source of truth; agents must not hand-edit it** — instructions say to use CLI/MCP "so metadata, file names, relationships, and history stay consistent."

## Human UX — features & delight

- **Terminal kanban**: `backlog board` renders a live board in the shell (interactive TUI in `src/ui/`: view switcher, filter popup, help popup, milestone swimlanes per BACK-24.02, status icons, task viewer with search); `backlog board export` writes a shareable markdown report.
- **Local web UI**: `backlog browser` serves a kanban at `http://127.0.0.1:6420` (hard-bound to 127.0.0.1 — `BROWSER_HOST` in `src/server/index.ts`; never exposed to the network). Features: drag-and-drop between columns, task create/edit forms, interactive acceptance-criteria checklist editor, dependency and label chip inputs, fuzzy search, milestone pages, statistics page, mermaid rendering in markdown, drafts list, mobile-responsive, live updates pushed over a WebSocket (`Bun.serve` `websocket` handler + content-store subscription). "Limits" are deliberate: single project, localhost-only, no auth (loopback trust), no hosted sync.
- **`backlog overview`** — statistics dashboard (counts by status/label/priority).
- `doctor` (repo health: duplicate IDs, config drift) and `cleanup` commands.
- VS Code extension ecosystem (`vscode-backlog-md`: issues panel, kanban, editing).
- The workflow copy is unusually good: every new task gets the project's Definition of Done checklist pre-filled; completed tasks remain in git as "a permanent record of what was attempted and why, legible to you, your team, and the next agent."

## Agent / AI integration (MCP tools by name from source)

MCP server: `backlog mcp start` (stdio; official one-liners for Claude Code, Codex, Gemini CLI, Kiro). Complete tool list from `src/mcp/tools/*/index.ts`:

- **Tasks**: `task_create`, `task_list`, `task_search`, `task_edit`, `task_view`, `task_archive`, `task_complete`
- **Milestones**: `milestone_list`, `milestone_add`, `milestone_rename`, `milestone_remove`, `milestone_archive`
- **Documents**: `document_list`, `document_view`, `document_create`, `document_update`, `document_search`
- **Definition of Done**: `definition_of_done_defaults_get`, `definition_of_done_defaults_upsert`
- **Workflow**: `get_backlog_instructions` (plus MCP **resources** `backlog://workflow/overview|task-creation|task-execution|task-finalization`)

Two distinctive mechanisms:

1. **CLI-first agent integration**: `backlog init`'s wizard prefers generating a short instruction file that tells agents to run `backlog instructions overview` **before every request**, and `backlog instructions task-creation|task-execution|task-finalization` before the corresponding phase (`src/guidelines/cli-instructions/*.md`). Guides encode house rules: search before creating, self-assign with `-a @your-name`, write the plan into the task before coding, verify AC before terminal status, write a final summary. Machine-readable output via `--plain` / `--json` (never both).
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

## Sources (URLs + local cloned file paths you verified)

- https://github.com/MrLesk/Backlog.md (clone: `/Users/boyd/wip/ticket/research/backlog-md`, HEAD 40482ca 2026-08-26)
- https://api.github.com/repos/MrLesk/backlog.md (stars/license/pushed_at), https://api.npmjs.org/downloads/point/last-month/backlog.md
- `README.md` (positioning, three checkpoints, web UI features, MCP client guides), `MANIFESTO.md` (core loop, source of truth), `AGENTS.md` (agent rules, `backlog instructions` mandate)
- `backlog/tasks/back-222.1 - Show-parent-and-subtask-hierarchy-in-the-web-task-details-modal.md` (canonical task file format: frontmatter, AC/DOD/PLAN/NOTES/FINAL_SUMMARY sentinels); `backlog/tasks/` (162 dogfood tasks)
- `src/mcp/tools/{tasks,documents,milestones,definition-of-done}/index.ts`, `src/mcp/tools/workflow/index.ts` (MCP tool names)
- `src/cli.ts` (command tree: task/draft/milestone/board/doc/decision/agents/config/browser/overview; `CONFIG_AVAILABLE_KEYS`), `src/server/index.ts` (127.0.0.1 bind, routes, websocket)
- `src/guidelines/cli-instructions/overview.md`, `src/guidelines/mcp/agent-nudge.md` (agent integration mechanics)
- `src/core/cross-branch-tasks.ts`, `src/core/{statistics,duplicate-task-repair}.ts`, `src/file-system/operations.ts` (locking), `src/utils/prefix-config.ts` (ID scheme)
- `src/ui/` (TUI board components), `src/web/components/` (web UI surface)
