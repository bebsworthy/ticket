# Cline Kanban (`npx kanban`) — research report

- **Status line** (verified 2026-11-14 via GitHub API + npm): https://github.com/cline/kanban · Apache-2.0 · TypeScript (Node ≥ 22; React 18 + Vite web UI, tRPC server) · **1,388 stars (1,287 on 2026-08-28) / 341 forks (305) / 319 open issues+PRs (209 issues / 110 PRs; was 287)**, last push 2026-11-13, last commit on `main` 2026-11-06 (a security dependency bump) · latest release **still v0.1.70 (2026-07-12)**, the same npm `kanban` version · install: `npx kanban` or `npm i -g kanban` (the npm package is literally named **`kanban`**), self-described "research preview" · **health: maintenance mode.** Since 2026-08-28, 2 commits on main (both security bumps), 0 issues closed, 13 issues opened, and 110 open PRs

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

## Changes since Aug 2026 (refreshed 2026-11-14)

- **No releases, no features.** v0.1.70 (2026-07-12) is still latest on GitHub and npm (`npm view kanban time`). It was the last feature-bearing release: Claude Code **auto mode** replaced bypass-permissions for autonomous tasks (PR #532, v0.1.69), and clear-done cleanup concurrency was bounded (#564). Since 2026-08-28, `main` received only PR #589 (2026-09-04: nanoid/electron/dompurify floors) and PR #679 (2026-11-06: electron ^41.10.7), both security hygiene by an outside contributor (`Myrcurial`); #679 was merged by a CONTRIBUTOR-association account (https://github.com/cline/kanban/pull/589, /pull/679).
- **Unmerged community features piling up**: Devin CLI as a task agent (#650), background-process lifecycle CLI commands (#658), Cline SDK custom OpenAI-compatible providers (#649), newer GPT reasoning models (#670), and several UI perf/crash fixes (#656, #661, #663). All are still unmerged as of 2026-11-14. Review state per PR was not checked.
- **New bugs that point at architecture limits** (all open; no fix merged):
  - lost board writes, where a stale board overwrites the server on a save conflict and Move to Done stops the session before the move saves (#674);
  - conversation history missing on every card after a server restart (#652);
  - a single ~100 KB prompt makes the whole board slow (#648);
  - the "bypass permissions" toggle actually launches `--permission-mode auto`, so cards stall when the classifier refuses (#644);
  - a shared terminal paused forever by one non-acking viewer (#665);
  - fractional-scaling crash (#653).
- **Community fork for chat notifications**: discussion #669 (2026-10-11) describes a fork where each card posts status to Telegram/Slack/Discord through the Cline hub as one message updated in place, asks questions **with options as buttons**, and accepts answers from chat that reach that card's agent (https://github.com/cline/kanban/discussions/669). It is not merged upstream.
- **Web/announcements**: there is no Cline blog post about Kanban after April 2026 (WebSearch 2026-11-14; announcement https://cline.bot/blog/announcing-kanban). Cline's own attention appears to be on the CLI/SDK. **Unverified** whether Kanban has been formally deprioritized.
- **Numbers**: stars 1,287 → 1,388 (+101), forks 305 → 341.

## Most-requested features (GitHub issues)

Query: `gh issue list -R cline/kanban --search "sort:reactions-+1-desc"` (open/closed), plus Discussions (57 total, "Feature Requests" category; ▲ = upvotes). Vote counts are low across the repo. The most-reacted items are provider/config **bugs** (#484 OpenAI-compatible providers can't be configured, 6👍/14 comments; #164 Ollama, #181 timeouts), not features. Features only:

| # | 👍/▲ | Comments | Ask | Status |
|---|---|---|---|---|
| [#91](https://github.com/cline/kanban/issues/91) | 6👍 | 1 | Reusable worktree slots (avoid per-task worktree creation cost in big monorepos) | Open |
| [D#547](https://github.com/cline/kanban/discussions/547) | ▲6 | 4 | Support ClinePass (`cline-pass`) provider | Open |
| [#448](https://github.com/cline/kanban/issues/448) | 5👍 | 3 | Multi-repository workspaces (one task spanning frontend+backend repos) | Open |
| [#166](https://github.com/cline/kanban/issues/166) / [#431](https://github.com/cline/kanban/issues/431) | 3👍 / 3👍 | 1 / 3 | Set agent/provider/model per task (and let the board agent set it) | Open |
| [#113](https://github.com/cline/kanban/issues/113) | 3👍 | 0 | Per-task reasoning-effort setting | Open |
| [#65](https://github.com/cline/kanban/issues/65) | 3👍 | 1 | Drag cards back into Backlog | Open |
| [D#543](https://github.com/cline/kanban/discussions/543) | ▲3 | 0 | Clear-chat button for the board-agent sidebar | Open |
| [#473](https://github.com/cline/kanban/issues/473) / [D#570](https://github.com/cline/kanban/discussions/570) | 2👍 / ▲2 | 1 / 0 | Dependency semantics: AND across multiple prerequisites; block moving to a column until the parent is done | Open |
| [D#594](https://github.com/cline/kanban/discussions/594) | ▲1 | 0 | `max_in_progress` WIP limit for concurrent tasks | Open |
| [D#669](https://github.com/cline/kanban/discussions/669) | ▲1 | 1 | Cards that report to and get answered from your chat app | Open (fork exists) |

**Themes**
1. **Per-task agent/model configuration** (#166, #431, #113, D#547). This is the biggest cluster, alongside the provider-config bug cluster.
2. **Worktree scale** (#91 reusable slots, #448 multi-repo).
3. **Richer dependency/flow control** (#473 AND, D#570 column gating, D#594 WIP limit).
4. **Board ergonomics** (#65, D#543).
5. **Reach the human where they are** (D#669 chat notifications with answer buttons).

## Implications for ticket (delta, 2026-11-14)

- **Cline Kanban is now a frozen reference, not a moving target.** Its core idea, a system-prompt-injected board manager driving a JSON CLI (idea #1), is still worth copying. Expect no new competitive pressure from it.
- **Its open bugs validate `ticket`'s storage choices.** Lost writes on save conflicts (#674) and history vanishing after a restart (#652) are what JSON-files-plus-optimistic-UI produces. Idea #5 (revision/etag) moves from "nice" to **must-have** for `ticket`'s web UI writes: reject stale writes rather than overwrite. Also keep large task bodies (#648) out of board-list payloads.
- **Dependency demand is specific**: AND across prerequisites, WIP limits, and gating columns on unmet blockers. If `ticket` adds links (idea #2), ship "ready = all blockers done" and an optional WIP cap from day one.
- **D#669 is `ticket`'s questions loop with a notification channel.** Questions with options as buttons, answered from a phone, routed back to the asking agent. A pluggable outbound notifier (webhook/ntfy) on `question add`, with answers flowing back through the existing answer path, is the natural extension. Mark it [moderate].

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
- GitHub API: `api.github.com/repos/cline/kanban` (2026-08-28: 1287 stars, pushed 2026-08-20; 2026-11-14: 1,388 stars, 341 forks, 319 open issues+PRs, pushed 2026-11-13)
- Refresh 2026-11-14: `gh release list -R cline/kanban`; `npm view kanban time`; `gh pr list -R cline/kanban --state merged|open`; issues https://github.com/cline/kanban/issues/674, /issues/652, /issues/648, /issues/644, /issues/91, /issues/448, /issues/484; discussions https://github.com/cline/kanban/discussions/669, /discussions/547, /discussions/594, /discussions/570; WebSearch "Cline Kanban update 2026" (no post-April official posts found)
