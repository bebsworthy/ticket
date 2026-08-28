# Claude Task Master (`task-master-ai`) — research report

- **Status line**: https://github.com/eyaltoledano/claude-task-master (now branded "Taskmaster" by Hamster, tryhamster.com) · MIT with Commons Clause (NOASSERTION on GitHub; "you may not sell this software or offer it as a service" — `bin/task-master.js` header, `docs/licensing.md`) · TypeScript/Node monorepo (npm package `task-master-ai`, v0.43.1) · 28,029 stars, 2,630 forks, 212 open issues as of Aug 2026; **last push 2026-04-28 — ~4 months quiet** · install: `npm i -g task-master-ai`, or run as MCP server via `npx -y task-master-ai`; ~82.6k npm downloads/month.

## What it is

Task Master is an **AI-orchestration task system**, not a team tracker. You write a PRD, it parses the PRD into a JSON task list with a dependency graph, scores complexity, expands big tasks into subtasks, and then hands the AI an always-current answer to "what should I work on next?" via MCP tools or CLI. The human's job is to review the plan (tasks/subtasks) and steer; the agent's job is to consume `next_task` and implement.

Positioning shift visible in the repo (README + `apps/cli`): the project is now part of **Hamster** — there is a cloud API storage backend ("briefs" = tags via API, `AuthManager`, `login`/`logout`/`export` CLI commands in `apps/cli/src/commands/`), an **autopilot** TDD state machine (branch-per-task, iterate-with-retry), and a `loop` command that drives Claude Code headless, **one task per iteration**. So it has grown from "Cursor helper" into an agent-execution harness.

Notably, **it is not git-native and not markdown-native**: the source of truth is `.taskmaster/tasks/tasks.json` (one JSON file), with optional generated per-task text files for human/agent reading. Commit activity stopped in late April 2026 while backlog.md and similar tools kept shipping — momentum has moved to the Hamster product line.

## Data model & core concepts

All state lives under `.taskmaster/` (self-hosted dogfood copy at `.taskmaster/` in the repo):

- **`.taskmaster/tasks/tasks.json`** — single source of truth. Two formats (`packages/tm-core/src/modules/storage/adapters/file-storage/format-handler.ts`): **legacy/tagged** = top-level keys are tag names, each holding `{tasks: [...]}` (e.g. `"master"`, `"loop"`); **standard** = `{tasks, metadata}`. Tags are therefore parallel task universes inside one file.
- **Task object** (from `.taskmaster/tasks/tasks.json`): `id` (integer; subtasks addressed as dotted `"1.2"`), `title`, `description` (one-liner), `status` (`pending|in-progress|review|done|deferred|cancelled`), `dependencies: [ids]`, `priority: high|medium|low`, `details` (implementation guidance), `testStrategy`, `subtasks[]`, bookkeeping (`previousStatus`, complexity fields).
- **Dependency graph**: plain ID array; `validate_dependencies` detects cycles/missing refs, `fix_dependencies` auto-repairs, `next` resolution only considers tasks whose deps are all done (`scripts/modules/task-manager/find-next-task.js`: builds a completed-ID set incl. subtasks, prefers **eligible subtasks of in-progress parents**, then top-level tasks, weighted by priority 3/2/1 and complexity score).
- **Complexity analysis** (`scripts/modules/task-manager/analyze-task-complexity.js` + `src/prompts/analyze-complexity.json`): an LLM pass over all tasks emits per-task `complexityScore` (1–10), `recommendedSubtasks`, `expansionPrompt`, `reasoning`; report saved to `.taskmaster/reports/task-complexity-report.json`; `expand_task` consumes it (tasks above threshold, default 5, get expanded).
- **Tags** (`add-tag --from-branch`, `use-tag`, `copy-tag`, `move --from-tag --to-tag`): one tag per git branch/workstream is the documented pattern (`docs/cross-tag-task-movement.md`); `state.json` holds `currentTag` so every command/MCP call is implicitly tag-scoped. Newer "briefs" = tags on Hamster's API storage.
- **`.taskmaster/config.json`**: `models.main / models.research / models.fallback` each with `{provider, modelId, maxTokens, temperature}`, plus globals (defaultNumTasks, defaultSubtasks, responseLanguage, telemetry, defaultTag).
- **`.taskmaster/state.json`**: current tag, metadata.
- **Generated per-task files** (legacy `generate` flow): `task_001_<tag>.txt` — a fixed plain-text template (`# Task ID / # Title / # Status / # Dependencies / # Details / # Test Strategy`, see `.taskmaster/tasks/task_001_tm-start.txt`) so an agent can read one task without parsing the whole JSON.

## Human UX — features & delight

- Rich terminal output (chalk/boxen ASCII art, dashboards, `task-master list`/`next`/`show 1,3,5`); interactive TUI/REPL command exists but `loadTUI()` returns null — "coming soon" (`scripts/modules/commands.js` ~line 5242).
- **VS Code extension** (`apps/extension`, marketplace `Hamster.task-master-hamster`): kanban board over the same tasks.json with drag & drop, columns Pending/In Progress/Review/Done/Deferred/Cancelled, task detail sidebar, MCP integration, real-time sync.
- `task-master sync-readme` — pushes the current task list into the repo's `README.md` so GitHub itself renders the board.
- **Human review of agent plans** happens at three points: review the PRD-derived task list (edit JSON / kanban), review `complexity-report` and expansion results before implementation, review via kanban status moves. There is no approve/merge gate for task edits — review is social, not enforced (the autopilot state machine is the first enforced gate).
- `task-master loop -n <iterations>`: runs Claude Code repeatedly, one pending task per iteration, with progress file `.taskmaster/progress.txt` and optional Docker `--sandbox` — a human checks the loop output rather than babysitting each task.

## Agent / AI integration (MCP tools by name from source)

MCP server: FastMCP over **stdio** (`mcp-server/src/index.js`), npm bin `task-master-mcp` / `task-master-ai`. Tool set is **selectively loadable** via `TASK_MASTER_TOOLS` env: `core` (7 tools), `standard`, `all`, or a comma-separated list (`mcp-server/src/tools/tool-registry.js`) — an explicit countermeasure against MCP tool-context bloat.

Complete registry (`mcp-server/src/tools/tool-registry.js`; JS tools in `mcp-server/src/tools/`, TS tools in `apps/mcp/src/tools/`):

- `initialize_project`, `models`, `rules`, `parse_prd`, `response-language`
- `analyze_project_complexity`, `complexity_report`, `expand_task`, `expand_all`, `scope_up_task`, `scope_down_task`
- `get_tasks`, `get_task`, `next_task`, `set_task_status`, `generate`
- `add_task`, `add_subtask`, `update` (bulk AI update), `update_task`, `update_subtask`, `remove_task`, `remove_subtask`, `clear_subtasks`, `move_task` (cross-tag)
- `add_dependency`, `remove_dependency`, `validate_dependencies`, `fix_dependencies`
- `list_tags`, `add_tag`, `delete_tag`, `use_tag`, `rename_tag`, `copy_tag`
- `research` (web-research with project context via research model)
- **autopilot** (TDD workflow state machine, `apps/mcp/src/tools/autopilot/`): `autopilot_start` (creates git branch, workflow state), `autopilot_resume`, `autopilot_next` (next subtask + tests), `autopilot_status`, `autopilot_complete`, `autopilot_commit`, `autopilot_finalize`, `autopilot_abort`

**Core set (default)**: `get_tasks`, `next_task`, `get_task`, `set_task_status`, `update_subtask`, `parse_prd`, `expand_task`.

**AI providers** (`src/ai-providers/`): anthropic, openai, google, google-vertex, azure, bedrock, openrouter, groq, perplexity, xai, zai, zai-coding, ollama, lmstudio, openai-compatible, plus zero-API-key local CLI providers: **claude-code, codex-cli, gemini-cli, grok-cli**. Roles: main / research / fallback, switchable at runtime with `models`.

Other integration surfaces: `task-master rules` installs instruction files for 10+ editor profiles (`src/profiles/`, `.cursor/rules`, `.kiro/steering`), a Claude Code plugin (`packages/claude-code-plugin`, `.claude-plugin/`), and a `taskmaster.mcpb` desktop bundle.

## Ops & architecture notes

- Turborepo monorepo: legacy JS core in `scripts/modules/` (commands, task-manager), new TS core `packages/tm-core` (storage adapters **file-storage** vs **api-storage** for Hamster cloud, workflow/loop/execution modules), `packages/tm-bridge` (remote tag ops), `apps/{cli,mcp,extension,docs}`. The two cores coexist — a visible migration in progress.
- No daemon: CLI and MCP server are stateless over the JSON file; concurrency handled by read-modify-write (file storage), which is why the API backend exists for teams.
- Anonymous telemetry on by default in config (`anonymousTelemetry: true`), opt-out flag.
- Tests: jest (unit/integration) + vitest + custom e2e runner (`tests/e2e/run_e2e.sh`).
- License nuance matters for benchmarking: Commons Clause forbids selling Task Master itself as a service.

## Ideas worth stealing for `ticket` (ranked 1–10 each; what + why for a local-first single-binary tracker with embedded web UI)

1. **First-class "next task" resolver** — `next` returns the single highest-priority task whose deps are satisfied, preferring subtasks of in-progress parents, optionally weighted by complexity. Expose as CLI command + MCP tool + web-UI banner ("work on this next"). This is Task Master's single stickiest idea: it turns a task list into an execution queue for an agent. `ticket`'s embedded web UI could show a "now" card. **[moderate]**
2. **MCP tool-count control (core/standard/all via env/config)** — 40 tools pollutes agent context; Task Master ships 7 by default. If `ticket` grows MCP tools, ship a small core set and allow opt-in expansion. **[trivial]**
3. **Complexity scoring feeding expansion** — an LLM pass writing `complexity 1–10 + recommended subtask count + expansion prompt` per task into a reviewable report file, then a command to expand above-threshold tasks. For `ticket`: keep the report as a git-friendly markdown artifact, wire into the existing question flow ("this looks complex — split?"). **[moderate]**
4. **PRD → tasks batch parser** — one command that takes a markdown requirements doc and emits N dependency-linked tickets for human review before any are started. Plays to `ticket`'s markdown mirror: generated tasks are immediately diffable in git. **[moderate]**
5. **`testStrategy`-style field separation** — keep `details` (how to implement) apart from acceptance/test guidance (how to verify). Cheap schema addition that materially improves agent output quality and human review. **[trivial]**
6. **Dependency validate/fix commands** — explicit `validate-dependencies` (cycles, dangling refs, done-tasks-with-open-deps) and `fix-dependencies` as a needs-attention exit-code surface in `ticket task check`. **[trivial]**
7. **Scope-up/scope-down as named operations** — one-command LLM reshape of a single task ("too big → split", "too vague → detail") with the delta shown to the human; Task Master ships these as dedicated MCP tools because agents constantly need them mid-flight. **[moderate]**
8. **Tag-per-branch contexts with `--from-branch`** — Task Master's tags answer "same repo, parallel workstreams". `ticket` projects could support a cheap "context" switch naming the current git branch so agents on different branches don't collide; mirror stays one file per task. **[hard]**
9. **Autopilot-style enforced state machine per task** (branch → implement subtask → run tests → commit → next, max attempts) — the boldest move from "tracker" to "execution harness"; for `ticket` a lighter version is a task lifecycle hook that refuses status transitions without a recorded verification note. **[hard]**
10. **`sync-readme`** — publish the current board/next-up into README.md for zero-setup GitHub visibility; trivially cheap for `ticket` given the markdown mirror already exists. **[trivial]**

## Sources (URLs + local cloned file paths you verified)

- https://github.com/eyaltoledano/claude-task-master (clone: `/Users/boyd/wip/ticket/research/claude-task-master`, HEAD c0c98d3 2026-04-23; pushed_at 2026-04-28)
- https://api.github.com/repos/eyaltoledano/claude-task-master (stars/license/pushed_at), https://api.npmjs.org/downloads/point/last-month/task-master-ai
- `README.md` (Hamster branding, install, providers, tool loading, commands)
- `mcp-server/src/tools/tool-registry.js`, `mcp-server/src/tools/index.js` (tool names, core set), `mcp-server/src/index.js` (stdio)
- `apps/mcp/src/tools/autopilot/start.tool.ts` (autopilot semantics)
- `.taskmaster/tasks/tasks.json`, `.taskmaster/tasks/task_001_tm-start.txt`, `.taskmaster/config.json`, `.taskmaster/state.json` (file formats)
- `scripts/modules/task-manager/find-next-task.js`, `scripts/modules/task-manager/analyze-task-complexity.js`, `src/prompts/analyze-complexity.json` (next resolution, complexity)
- `scripts/modules/commands.js` (CLI command list, tags, tui stub)
- `packages/tm-core/src/modules/storage/adapters/file-storage/{format-handler,path-resolver}.ts` (formats), `packages/tm-core/src/modules/storage/adapters/api-storage.ts` (cloud)
- `apps/extension/README.md` (kanban), `apps/cli/src/commands/loop.command.ts`, `apps/cli/src/commands/briefs.command.ts` (loop/briefs)
- `src/ai-providers/` (provider list), `bin/task-master.js` (license header)
