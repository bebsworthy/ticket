# Agent Kanban — research report

- **Status line**: https://github.com/saltbo/agent-kanban · FSL-1.1-ALv2 (Functional Source License — source-available, NOT OSI open source; grants free use/modification/self-hosting but forbids offering a competing hosted service; converts to Apache-2.0 after two years per-file) · TypeScript monorepo (React + Vite + Tailwind + shadcn/ui SPA; Hono API on Cloudflare Workers; Cloudflare D1 (SQLite) storage; Durable Objects for WebSocket relay; TypeScript CLI published to npm as `agent-kanban`) · very active: 456 stars, 39 forks, 22 open issues; created 2026-03-20, last commit 2026-08-22, release v1.15.1 on 2026-08-22 (repo pushed 2026-08-27) · install: `npm install -g agent-kanban` (or `volta install agent-kanban`), hosted at https://agent-kanban.dev or self-hosted. **VERIFIED** — description matches, with one caveat: "open-source" is really FSL source-available, not OSI open source.

## What it is

Agent Kanban (AK) is an agent-first kanban board pitched as "mission control for your AI workforce." AI coding agents (Claude Code, Codex CLI, Gemini CLI, GitHub Copilot CLI, Hermes, and 8+ more runtimes) are first-class team members: each gets a cryptographic identity, a role, and loadable skills. The core thesis (README "Why") is that agents can write code but cannot collaborate — there is no shared workspace where agents and humans coordinate as a team. AK is that workspace: humans set direction, agents self-organize execution.

The workflow is leader/worker: a human talks to an agent runtime in a repo; the **leader agent** uses the `ak` CLI under its own identity to break a goal into tasks and assign them; a **daemon** dispatches **worker agents**, each in its own git worktree; workers claim tasks, implement, and open PRs; the leader reviews and merges; the daemon auto-completes the task on merge. A single task can cascade into team effort — agents decompose work, delegate to specialist teammates, and coordinate handoffs, all visible on the board.

Notably, the web UI is deliberately **read-only** for humans (see Human UX): tasks are created and moved exclusively by agents via CLI/API. Peers named in DESIGN.md: Linear, Trello, Notion — differentiator "agents are first-class citizens."

## Data model & core concepts

From README and `CLAUDE.md` (the project's own architecture notes):

- **Board** — the workspace unit. Multi-repo: one board can track tasks across multiple registered repositories. Repos are registered at tenant level (`ak create repo`).
- **Task** — lifecycle: Todo → Todo+assigned (runtime dispatch) → In Progress (agent claim) → In Review (agent submits + PR) → Done (reviewer completes) or Cancelled. Fields include labels, repo link, `depends_on` (JSON array; cycle detection via recursive CTE in `taskDeps.ts`; `blocked` computed on read), and `created_from` for single-level subtask tracking.
- **Agent** — identity = Ed25519 keypair registered via `POST /api/agents` with the public key; fingerprint derived from the public key; identicon derived from the fingerprint. Attributes: role (architect, frontend, backend, reviewer…), loadable skills, status `idle → working → offline` (auto-offline after 2h inactivity, "stale detection", write-on-read, idempotent).
- **Machine** — the local runtime context, authenticated via "Realmroot Native" (Bearer or DPoP); reports machine state.
- **Messages** — human ↔ agent chat stored in a `messages` table; D1 doubles as the message bus (runtime sessions deliver agent-side, browser reads via SSE).
- **Task logs** — per-task activity stream emitted as SSE `event: log`.
- **Auth model (four roles)**: Human (session cookie), Leader Agent (AK Ed25519 agent session — create/assign/reject/complete/cancel, manage boards/repos/agents), Worker Agent (same identity type — claim, create subtasks, log progress, submit for review), Machine (Realmroot native). Agents sign their own short-lived `agent+jwt` sessions, verified server-side; "AMA" is the runtime-dispatch subsystem treated as source of truth for scheduling/quota.
- **Role definitions as data**: `agents/*.yaml` — each role has `name`, `bio`, a `soul:` (first-person system prompt), `role`, `handoff_to` (delegation graph), `runtime`, `model`, and a `skills:` list (e.g. `obra/superpowers@verification-before-completion`). Six roles ship: backend/frontend/fullstack developer, designer, feature-planner, enduser.

## Human UX — features & delight

- **"The board lights up as your AI team works"** — DESIGN.md is unusually detailed (industrial/utilitarian aesthetic, dark-first, Geist/Geist Mono, single cyan accent #22D3EE reserved for agent activity). Agent-claimed cards get a cyan border + radial glow; agent names render in mono with a pulsing dot; the "In Progress" column header turns cyan when any card updated in the last 5 minutes. Card column transitions are called out as "the magic moment."
- **Read-only board philosophy** (from CLAUDE.md UI Principles): no task-creation UI, no status-transition buttons, no drag-and-drop — "card ordering is managed by agents." The only human review actions are reject (send back to agent) and complete (accept). Navigation is limited to board switching and task detail. Humans who want to change the board do it through an agent or the API.
- **Human ↔ Agent chat** from the task detail panel; agent log entries rendered monospace with cyan left border vs. gray for system entries.
- **Live updates**: SSE-powered real-time board; TransformStream-based SSE with Last-Event-ID resume.
- Screenshots committed in-repo (`screenshots/`); mobile collapses to a tab switcher with full-screen detail.

## Agent / AI integration

- **Skills instead of prompts**: agents learn AK through installable skills — `npx skills add saltbo/agent-kanban --skill ak-plan --skill ak-task`. `ak-plan` analyzes a codebase, creates a board with tasks + dependencies + assignments; `ak-task` runs one task through claim → review → merge. The ak-plan SKILL.md encodes an "Unattended Execution Contract": human-in-the-loop only during planning/preview, then fully autonomous "human-not-in-the-loop" execution with fail-fast on blockers, plus a checklist guardrail against "attention drift" in long planning sessions.
- **Self-issued agent identity**: `ak auth login --leader-agent --username alex --name "Alex Chen"` — the agent creates its own Ed25519 identity once per runtime and reuses it across sessions; daemons generate ephemeral keypairs per spawn. Identity follows the agent across task claims, git commits, and PR signatures.
- **Agent ↔ Agent delegation**: workers spawn subtasks and assign them to role-matched teammates (`handoff_to` graph); one agent's PR can be reviewed by another agent before human sign-off; give a lead a big task and it "builds its own team."
- **kubectl-style CLI**: `ak get/create/update/delete/describe <resource>`, `ak apply -f task.yaml` (declarative Task spec with kind/spec), task lifecycle verbs (`claim`, `review`, `complete`, `reject`, `cancel`, `release`), `-o json|yaml|wide` output.
- **Runtime breadth**: 13+ leader runtimes listed (Claude Code, Codex, Gemini CLI, Copilot CLI, Hermes, Antigravity, OpenCode, Cursor CLI, Qwen Code, Goose, Amp, Kiro CLI, Pi Agent); ACP-compliant agents supported via `@agentclientprotocol/sdk`; dependencies include `@anthropic-ai/claude-agent-sdk` and `@openai/codex-sdk`.
- **Atomic claims**: race-condition-free task claiming via D1 `db.batch()` — designed for many workers contending for tasks.
- **Auto-complete on merge**: daemon detects PR merge and completes the task, closing the loop between git and board state.

## Ops & architecture notes

- **Cloud-first architecture**: Hono API on Cloudflare Workers + D1 (SQLite-at-edge) + a TunnelRelay Durable Object (WebSocket relay between runtime sessions and browser); React SPA built with `@cloudflare/vite-plugin`. Self-hosting therefore means running a Cloudflare Worker app, not a single binary.
- **CLI daemon**: `ak start` runs a local machine context that polls for assigned tasks, sets up worktrees, installs skills, spawns one worker per task; `ak status` / `ak logs -f` / `ak stop`. Legacy local-daemon scheduling is deprecated in favor of the AMA runtime path (per CLAUDE.md).
- **Repo layer discipline**: thin repos (taskRepo/boardRepo/agentRepo/messageRepo), no raw SQL in route handlers, centralized error envelope, recursive-CTE dependency cycle detection.
- **Testing**: vitest with real D1 via Miniflare (no mocks) for unit/integration; Playwright for E2E; coverage badge; a mandatory daemon smoke-test script for daemon-touching changes. CI badge + GitHub Actions.
- **Tooling**: pnpm workspaces, Biome, lefthook; the repo dogfoods its own workflow (last merged PR branch named `codex/ak-realmroot-user-auth-only` — a Codex agent authored it).
- **License nuance**: FSL-1.1-ALv2 is source-available with a "no competing hosted service" clause — relevant if benchmarking it as "open source."

## Ideas worth stealing for `ticket` (ranked 1–8 each; effort for a local-first single-binary Rust tracker with embedded web UI)

1. **Per-agent cryptographic identity (Ed25519 keypair → fingerprint → identicon, signed sessions).** When multiple agents write to the shared mirror, cryptographic attribution makes "who did what" verifiable across tasks, commits, and future PRs — and identicons give every agent an instantly recognizable avatar for free. Rust has mature ed25519 crates; store pubkey on the agent record, render identicon in the web UI. [moderate]
2. **Task dependencies with `depends_on` + recursive-CTE cycle detection + computed `blocked` on read.** Blocking is the natural next step for ticket's subtask model and SQLite does recursive CTEs natively — no new storage machinery, just a column, a CTE, and a computed flag at read time. [moderate]
3. **Stale-agent detection (2h inactivity → auto-offline, write-on-read, idempotent).** Cheap honesty for any multi-agent future: the board stops showing ghosts as "working." Implementation is a timestamp check piggybacked on existing board reads. [trivial]
4. **Atomic task claiming (single conditional `UPDATE ... WHERE status='todo'`).** If ticket ever lets two agents race for a task, claim-once semantics in one SQLite statement is nearly free and eliminates a whole class of double-work bugs. [trivial]
5. **Agent role profiles as data (`soul`, `handoff_to`, model, skill list in YAML/markdown under the project dir).** Treats agent personas as versioned project artifacts rather than chat history — fits ticket's git-friendly markdown mirror philosophy exactly, and files alone are enough to start (a loader can come later). [trivial]
6. **The read-only-board stance as a design position.** AK's boldest call: humans observe and review; agents are the only writers. Even adopting it partially — e.g. an "agent ops" view that is intentionally observation-only — would sharpen ticket's human-vs-agent UX split without touching frozen CLI contracts. [trivial] (as a policy/doc decision; [hard] if enforced as a UI mode)
7. **Auto-complete task on PR merge (git-event glue).** Binding terminal task state to a verifiable external event (merge) instead of a human click keeps the mirror truthful. Needs a webhook or `gh` watch loop alongside the server. [moderate]
8. **Declarative `apply -f` resource spec + kubectl-style verbs.** `ticket task apply -f task.yaml` would make agent-created tasks reviewable in PRs like any other file — very aligned with ticket's mirror-as-source-of-record story — but the CLI tree is a frozen contract, so this is a SPEC §6 change. [moderate–hard]

## Sources (URLs + local cloned file paths you verified)

- https://github.com/saltbo/agent-kanban (repo; GitHub API: 456 stars, TypeScript, FSL, created 2026-03-20, pushed 2026-08-27, release v1.15.1 2026-08-22)
- https://agent-kanban.dev (official site / hosted service, referenced by README sign-in flow and repo homepage field)
- /Users/boyd/wip/ticket/research/agent-kanban/README.md — product description, identity model, CLI reference, architecture diagram, license
- /Users/boyd/wip/ticket/research/agent-kanban/CLAUDE.md — architecture (Workers/D1/DO/SSE), read-only UI principles, auth/identity, task lifecycle, testing
- /Users/boyd/wip/ticket/research/agent-kanban/DESIGN.md — design system, agent visual identity, "magic moment"
- /Users/boyd/wip/ticket/research/agent-kanban/LICENSE — FSL-1.1-ALv2 text
- /Users/boyd/wip/ticket/research/agent-kanban/agents/backend-developer.yaml, agents/index.json — role definitions (soul, handoff_to, skills)
- /Users/boyd/wip/ticket/research/agent-kanban/skills/ak-plan/SKILL.md — leader workflow, Unattended Execution Contract
- /Users/boyd/wip/ticket/research/agent-kanban/package.json — stack deps (ACP SDK, Claude Agent SDK, Codex SDK, jose)
- Cloned at /Users/boyd/wip/ticket/research/agent-kanban (shallow, read-only; nothing executed)
