# Cline Kanban (`npx kanban`) — research report

- **Status line**: https://github.com/cline/kanban · Apache-2.0 · TypeScript (Node ≥ 22; React 18 + Vite web UI, tRPC server) · ~1,287 stars / 305 forks / 287 open issues, last push 2026-08-20 (last commit in clone: 2026-08-11) · install: `npx kanban` or `npm i -g kanban` — npm package is literally named **`kanban`**, v0.1.70, self-described "research preview"

**Existence verified.** The product described in the brief is real and matches: repo `cline/kanban`, npm package `kanban` (not `cline-kanban`), README line 49: *"open the sidebar chat and ask your agent to break work down into tasks for you. Kanban injects board-management instructions into that session so you can simply ask it to add tasks, link tasks, or start work on your board."*

## What it is

A zero-install local web app that turns a git repo into a kanban board where **each card is a live CLI coding-agent task** ("a replacement for your IDE better suited for running many agents in parallel and reviewing diffs"). Run `npx kanban` from the root of any git repo; it detects installed CLI agents (claude, codex, cline, droid, kiro, gemini, opencode), launches a local webserver, opens the browser — no account. Each task card runs its agent in a dedicated **ephemeral git worktree** with its own terminal. Cards support **dependency links** so finishing one card auto-starts the next, and **auto-review** (auto-commit or auto-open-PR) so chains of cards complete autonomously.

## Data model & core concepts

Storage is plain JSON under `.cline/kanban/` inside the repo (`src/state/workspace-state.ts`):

- `index.json` — workspace registry (`{version: 1, entries: {workspaceId → repoPath}, repoPathToId}`); workspaces are 1:1 with git repos.
- `board.json` — the board: `{columns: [...], dependencies: [...]}` (zod `runtimeBoardDataSchema`, `src/core/api-contract.ts:187`).
- `sessions.json` — per-task agent session summaries; `meta.json` — `revision` + `updatedAt` for optimistic concurrency.
- Worktrees live in `.cline/worktrees/`.

Columns in code: `backlog`, `in_progress`, `review`, `trash` — where **the `trash` column is titled "Done"** (done tasks are trashed, reversible via "tracked resume IDs"). The CLI also accepts `trash` as an alias of `done`.

**Card** (`runtimeBoardCardSchema`): `id`, `title` (optional — **derived from the prompt when absent**), `prompt` (the load-bearing field: the agent brief), `startInPlanMode`, `autoReviewEnabled` + `autoReviewMode: commit|pr`, `images`, `agentId` (which CLI agent), `baseRef` (git base branch), `createdAt/updatedAt`, plus cline-specific model/provider settings.

**Dependency** (`runtimeBoardDependencySchema`): `{id, fromTaskId, toTaskId, createdAt}` — a first-class board entity, not a card field. Link semantics (from the injected CLI reference): `--task-id` waits on `--linked-task-id`; when a task in review moves to done, **linked backlog tasks automatically start**. If both tasks are in backlog, order is preserved and the arrow reorients so it points into the prerequisite.

## Human UX — features & delight

- Drag-and-drop board (React `@hello-pangea/dnd`), ⌘+click cards to chain dependencies.
- Per-card status at a glance: agent runtime hooks surface each card's **latest message or tool call** on the card face.
- Click a card → embedded **agent TUI**, full diffs, **checkpoint-based diffs**, and **line comments you can send back** to the agent.
- Per-card plan mode (`start-in-plan-mode`) for safer starts.
- Ship flow: one-click **Commit** or **Open PR** (implemented as "dynamic agent prompts"), or enable auto-commit/auto-PR per card.
- Git UI in the navbar: history browsing, branch switching, fetch/pull/push.
- Deliberately raw: the README warns it "uses experimental features of CLI agents like bypassing permissions and runtime hooks." Symlinked gitignored paths (e.g. `node_modules`) into each worktree so parallel agents skip reinstalling.

## Agent / AI integration (how the agent drives the board)

The core mechanism is `src/prompts/append-system-prompt.ts` (316 lines): the app **appends a system prompt to the sidebar agent's session**. Verbatim behavior:

- The agent is redefined as a **board manager, not a coder**: "CRITICAL: You are NOT a coding agent … NEVER edit, create, delete, or modify any files … your only job is to manage the Kanban board using the Kanban CLI commands listed below." Implementation requests are redirected to task creation.
- The agent drives the board through the **`kanban` CLI, whose commands all return JSON**: `task list / create / update / done / delete / link / start …` with flags like `--prompt`, `--base-ref`, `--auto-review-mode commit|pr`, `--task-id`/`--linked-task-id` for links.
- The prompt is **agent-aware and install-aware**: it resolves the correct command prefix (`kanban`, `npx -y kanban`, `pnpm dlx kanban`, …) from how the binary was launched, and gives per-agent Linear-MCP setup instructions depending on whether the current session is cline/claude/codex/gemini/opencode/droid/kiro.
- Composition rules for autonomous pipelines are spelled out in the prompt: enable auto-commit on each task in a chain → A finishes, auto-commits, moves to done → B auto-starts → C auto-starts.
- The reverse direction (board → agents) is plain process spawning: each card's `prompt` becomes the CLI agent invocation in its worktree; runtime hooks feed status back to the card.

So: no MCP server, no API — the integration surface is **system-prompt injection + a JSON-returning CLI**. That is the whole trick, and it works with any CLI agent that can run shell commands.

## Ops & architecture notes

- npm monorepo: `src/` (Node server + CLI, bin `kanban`) + `web-ui/` (React 18, Vite, tRPC client) + `packages/desktop`. Tests with Vitest (+ Playwright for web-ui), Biome lint/format, Husky, Sentry source-map upload on build. Web UI is built and copied into `dist/web-ui` at publish time.
- Server: local HTTP runtime server (`src/server/runtime-server.ts`), workspace registry, shutdown coordinator, process-termination handling; a **locked file system** (`src/fs/locked-file-system.ts`) serializes writes to the JSON state files.
- zod schemas everywhere as the API contract (`src/core/api-contract.ts`); state files carry an explicit `INDEX_VERSION` and per-save `revision`.
- Telemetry: PostHog in the web UI; updater logic detects npx/global/pnpm installs to auto-update at shutdown.
- No accounts, no remote: everything is local files + git. Multi-workspace: the index maps any number of repos.

## Ideas worth stealing for `ticket` (ranked 1–8)

1. **Publish a board-management instruction block the agent injects, driven by the existing JSON CLI.** Cline's whole agent integration is one templated system prompt teaching an agent to use a JSON-returning CLI — no MCP needed. `ticket` already has a CLI and an AGENTS.md skill block; adding a `ticket agent instructions` command that emits a curated "you are the board manager, here are the task commands" prompt (usable via any agent's system-prompt-append mechanism) would give the same experience. Why: turns `ticket` from a tracker an agent *can* use into one an agent is *briefed* to use. [moderate]
2. **First-class dependency links with auto-start semantics** (when a prerequisite hits done, linked backlog tasks become ready/started). Cline makes dependencies a board-level entity with explicit wait-direction and arrow reorientation, and pairs them with auto-advance to get autonomous pipelines. Why: `ticket` is markdown/SQLite-first; a "ready when upstream done" rule makes the board agent-drivable without the agent polling. [moderate]
3. **Per-task "on done" automation modes** (`auto-review-mode: commit|pr` generalized to "run this command when I move to done"). Tiny concept, huge composability with #2. Why: single-binary local tracker can shell out to git the same way. [moderate]
4. **Title derived from body when title omitted.** Cards are just prompts; titles are optional and auto-extracted. Why: lowers friction for agent-created tasks where a title is boilerplate; trivially applies to `ticket task new`/mirror rendering. [trivial]
5. **State file revision numbers for optimistic concurrency** (`meta.json` revision + updatedAt, zod-validated index with self-check refinements). Why: `ticket` has SQLite and a mirror; exposing a board revision/etag would make the embedded web UI and concurrent CLI+agent writers conflict-safe and cheaply pollable. [trivial]
6. **Show "latest agent message/tool call" on the card face.** A tiny status line per card sourced from runtime hooks, so a human can watch N parallel agents from one glance. Why: the embedded web UI could render last-activity metadata per task without opening the task. [moderate]
7. **Per-task ephemeral git worktree start command** (`ticket task start` → worktree + symlinked gitignored paths). Cline's symlink trick (`task-worktree.ts` writes a managed exclude block into `.git/info/exclude`) is the practical detail that makes parallel agents cheap. Why: fits `ticket`'s git-centric model; agents for two tasks never collide. [moderate]
8. **Checkpoint diffs + line comments routed back to the agent.** Review UX where human comments on a diff become input for the next agent turn. Why: closes the human-review loop for agent-produced work; high value but needs diff storage and UI investment. [hard]

## Sources (URLs + local cloned file paths verified)

- https://github.com/cline/kanban (repo overview, README, stars)
- https://www.npmjs.com/package/cline and https://cline.bot/cli (ecosystem context)
- https://cline.ghost.io/announcing-kanban and https://cline.bot/blog/20-one-shot-prompts-that-turn-kanban-into-an-autonomous-coding-machine (positioning)
- Cloned repo (shallow): `/Users/boyd/wip/ticket/research/cline-kanban`
  - `README.md` (install, sidebar-injection claim, worktree/terminal model)
  - `package.json` (name `kanban`, v0.1.70, bin, engines node ≥22)
  - `src/prompts/append-system-prompt.ts` (full injected board-manager system prompt + JSON CLI reference; verified verbatim)
  - `src/state/workspace-state.ts` (JSON storage layout, columns incl. `trash` titled "Done")
  - `src/core/api-contract.ts` (card/dependency/board zod schemas)
  - `src/workspace/task-worktree.ts` (worktree symlink machinery)
  - `web-ui/package.json` (React 18 stack)
- GitHub API: `api.github.com/repos/cline/kanban` (1287 stars, Apache-2.0, pushed 2026-08-20)
