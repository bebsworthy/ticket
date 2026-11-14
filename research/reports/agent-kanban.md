# Agent Kanban — research report

- **Status line** (verified 2026-11-14 via GitHub API + shallow clone of `main`): https://github.com/saltbo/agent-kanban · FSL-1.1-ALv2 (Functional Source License — source-available, NOT OSI open source; grants free use/modification/self-hosting but forbids offering a competing hosted service; converts to Apache-2.0 after two years per-file) · **v2.0.0 (`VERSION`/`package.json`, untagged)**: single TypeScript pnpm package — React + Vite SPA and Hono API shipped as one Cloudflare Worker on D1; the `agent-kanban`/`ak` CLI and daemon are **removed** in favour of Realmroot Toolbox (identity/tool access) + Enbor (agent runtime) · **504 stars (was 456), 42 forks (was 39), 13 open issues + 1 open PR (was 22 open issues+PRs combined)**; created 2026-03-20, last commit 2026-11-12 (a dependency bump; last feature commit 2026-09-13), repo pushed 2026-11-13 · versions: last git tag v1.15.1 (2026-07-28), last GitHub Release object v1.13.4 (2026-05-19), npm `agent-kanban@latest` = 1.15.1 (a 1.16.0 published 2026-08-22 is no longer installable); no v2 tag or release yet · install (v2): `pnpm install && pnpm db:migrate && pnpm dev` for local dev, or the hosted https://agent-kanban.dev; agents use `realmroot toolbox …`. The old `npm install -g agent-kanban` installs the legacy v1 CLI. Health: active but single-maintainer, burst-driven (69 commits 2026-09-02 → 2026-11-12, almost all 2026-09-02..09-13). **VERIFIED**; the 2026-08-28 description below is v1 and is marked where stale.

## What it is

> **Stale since v2 (2026-09-02):** the leader/worker split, the `ak` CLI, the local daemon, and self-issued Ed25519 identities described below are v1. In v2 there is one uniform Agent model (Realmroot actor); any authorized human *or other Agent* reviews, and an assignee can never accept or reject its own submission (ADR 0004). Execution and scheduling moved out to Enbor. See "Changes since Aug 2026".

Agent Kanban (AK) is an agent-first kanban board pitched as "mission control for your AI workforce." AI coding agents (Claude Code, Codex CLI, Gemini CLI, GitHub Copilot CLI, Hermes, and 8+ more runtimes) are first-class team members: each gets a cryptographic identity, a role, and loadable skills. The core thesis (README "Why") is that agents can write code but cannot collaborate — there is no shared workspace where agents and humans coordinate as a team. AK is that workspace: humans set direction, agents self-organize execution.

The workflow is leader/worker: a human talks to an agent runtime in a repo; the **leader agent** uses the `ak` CLI under its own identity to break a goal into tasks and assign them; a **daemon** dispatches **worker agents**, each in its own git worktree; workers claim tasks, implement, and open PRs; the leader reviews and merges; the daemon auto-completes the task on merge. A single task can cascade into team effort — agents decompose work, delegate to specialist teammates, and coordinate handoffs, all visible on the board.

Notably, the web UI is deliberately **read-only** for humans (see Human UX): tasks are created and moved exclusively by agents via CLI/API. Peers named in DESIGN.md: Linear, Trello, Notion — differentiator "agents are first-class citizens."

## Data model & core concepts

> **v2 correction:** Agent identity is now a Realmroot OIDC subject, not an AK-held Ed25519 keypair; Leader/Worker/Machine roles and the `agents/*.yaml` role files are gone from the repo (Agents/Machines are *projections* of Enbor resources, ADR 0006). Tasks now carry **Notes** (append-and-follow task communication) and a **Claim** that records the exact runtime + Enbor Session ("verified execution provenance"). Lifecycle is unchanged (Todo → assigned → In Progress → In Review → Done/Cancelled; reject returns to In Progress). v1 Agent/Machine/Session/mailbox/GPG rows are left in D1 untouched and unread.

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

> **v2 correction:** the kubectl-style `ak` CLI, `ak apply -f`, `ak start` daemon and 13-runtime list are gone. Agents now call generic verb-first resource operations (`realmroot toolbox get|post|patch agent-kanban/tasks…`) driven by a live **OpenAPI** document (interactive docs added #264); the only bespoke command is `task wait <id> <state> --wait-seconds N`. Idempotency keys are mandatory on mutations. Skills are now `ak-worker`, `ak-maintainer` (new, 2026-09-13), `ak-task`, `ak-plan`.

- **Skills instead of prompts**: agents learn AK through installable skills — `npx skills add saltbo/agent-kanban --skill ak-plan --skill ak-task`. `ak-plan` analyzes a codebase, creates a board with tasks + dependencies + assignments; `ak-task` runs one task through claim → review → merge. The ak-plan SKILL.md encodes an "Unattended Execution Contract": human-in-the-loop only during planning/preview, then fully autonomous "human-not-in-the-loop" execution with fail-fast on blockers, plus a checklist guardrail against "attention drift" in long planning sessions.
- **Self-issued agent identity**: `ak auth login --leader-agent --username alex --name "Alex Chen"` — the agent creates its own Ed25519 identity once per runtime and reuses it across sessions; daemons generate ephemeral keypairs per spawn. Identity follows the agent across task claims, git commits, and PR signatures.
- **Agent ↔ Agent delegation**: workers spawn subtasks and assign them to role-matched teammates (`handoff_to` graph); one agent's PR can be reviewed by another agent before human sign-off; give a lead a big task and it "builds its own team."
- **kubectl-style CLI**: `ak get/create/update/delete/describe <resource>`, `ak apply -f task.yaml` (declarative Task spec with kind/spec), task lifecycle verbs (`claim`, `review`, `complete`, `reject`, `cancel`, `release`), `-o json|yaml|wide` output.
- **Runtime breadth**: 13+ leader runtimes listed (Claude Code, Codex, Gemini CLI, Copilot CLI, Hermes, Antigravity, OpenCode, Cursor CLI, Qwen Code, Goose, Amp, Kiro CLI, Pi Agent); ACP-compliant agents supported via `@agentclientprotocol/sdk`; dependencies include `@anthropic-ai/claude-agent-sdk` and `@openai/codex-sdk`.
- **Atomic claims**: race-condition-free task claiming via D1 `db.batch()` — designed for many workers contending for tasks.
- **Auto-complete on merge**: daemon detects PR merge and completes the task, closing the loop between git and board state.

## Ops & architecture notes

> **v2 correction:** no Durable Object relay and no CLI daemon in-repo; layered `server/{domain,usecases,adapters,auth,http,worker}`; behavior specified as Gherkin `spec/*.feature` with `[spec: capability/scenario]` markers on proving tests (ADR 0010, `pnpm lint:spec`); 12 ADRs under `docs/adr/`. Upgrade guard refuses to migrate while any v1 task is todo/in_progress/in_review.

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

## Changes since Aug 2026 (refreshed 2026-11-14)

- **v2.0 is a ground-up rebuild (breaking).** Commit `feat!: rebuild Agent Kanban for Realmroot Toolbox` (2026-09-02, PR #240) followed by `refactor!: adopt the Enbor agency contract` (2026-09-03). The maintainer's pinned issue #280 says v2 "remove[s] the cli `agent-kanban` / `ak`" and moves to `realmroot` + `enbor-runner`; Enbor is the renamed "any-managed-agents / AMA" runtime. https://github.com/saltbo/agent-kanban/issues/280
- **Platform split.** AK now owns only Boards, Repositories, Tasks, Notes, dependencies, lifecycle, review policy and public board views. Identity, Agent config, Runners, scheduling and Sessions belong to two other projects by the same author (https://realmroot.dev, https://enbor.realmroot.dev). Self-hosting now needs those services plus OIDC secrets, so AK is no longer usable standalone. (README)
- **New features:** **public read-only board views** with share slugs, live follow and a "Tasks badge" (`spec/public-boards.feature`); interactive OpenAPI docs (#264); Inbox notifications to assigned Agents after each lifecycle commit, with idempotent key `ak:<event>:<taskId>:<taskVersion>` (ADR 0009); signed Task→Session observation, so humans can inspect the exact bound session "without gaining runtime control" (ADR 0008); default GitHub-permission provisioning on Agent creation (#275–#279); paginated Agents/Machines pages (#270); a `docs/product-principles.md` that softens "read-only board" into "observation and review first".
- **Deprecations / removals:** the `ak` CLI, local daemon, `ak apply`, Leader/Worker role types, `agents/*.yaml` personas, GPG/mailbox and AK-held Ed25519 identity. v1 data semantics migration is explicitly deferred (ADR 0011, #256).
- **Release hygiene lags.** No v2 tag, GitHub Release or npm publish. GitHub Releases stop at v1.13.4, tags at v1.15.1. Since 2026-09-13 there has been one dependency bump (2026-11-12). **Unverified:** whether agent-kanban.dev already runs v2 (the README links it as "live", but I did not sign in).
- **Numbers:** stars 456→504, forks 39→42, open issues 22 (incl. PRs)→13 issues + 1 PR. Six issues opened since 2026-08-28, all by the maintainer.

## Most-requested features (GitHub issues)

Demand signals are almost absent. A search for `reactions:>0` finds **zero** issues in the repo, so every issue has 0 👍. Most issues are filed by the maintainer or by the maintainer's agents (skill-tuning tickets such as "ak-plan: …", plus `[killswitch]` cost-alert bots). Ranked by comments and recency instead:

| # | 👍 | Ask | Status |
|---|---|---|---|
| [#280](https://github.com/saltbo/agent-kanban/issues/280) | 0 | v2.0 feedback collection (pinned call for integration/UX problems) | open |
| [#194](https://github.com/saltbo/agent-kanban/issues/194) | 0 (4 comments) | Leader can't recover a merged PR when its task stays in_progress | open (v1) |
| [#174](https://github.com/saltbo/agent-kanban/issues/174) | 0 | Backend pagination + virtualized columns for large boards | open |
| [#241](https://github.com/saltbo/agent-kanban/issues/241) | 0 | Stable composite cursor for incremental Task Note reads | open |
| [#190](https://github.com/saltbo/agent-kanban/issues/190) / [#209](https://github.com/saltbo/agent-kanban/issues/209) | 0 | Support more runtimes (Qoder CLI; OpenCode) | #190 open; #209 closed |
| [#227](https://github.com/saltbo/agent-kanban/issues/227) | 0 | Resumed worker should reuse the existing PR instead of opening a new branch | open |

Recurring theme in closed issues (#197, #198, #208, #213, #215, #229, #239): **task state drifting from PR/session reality.** Examples are the PR monitor missing merges, "done" while the PR was still a draft, and workers silently abandoned mid-task. These bugs were the main motivation for v2's Session-bound Claims.

## Implications for ticket (Nov 2026 delta)

- AK has moved from "single-tool board + CLI" to "one service in a three-service cloud platform". That *widens* ticket's local-first, single-binary, zero-account differentiation. Idea #1 (Ed25519 identity) and #8 (`apply -f`) above are now based on abandoned v1 designs. Idea #1 is still valid on its own terms, but AK no longer proves it out.
- The new ideas worth noting are cheap: (a) **"assignee cannot accept own submission"** as a review rule, which maps onto ticket's agent↔human questions loop and any review state; (b) an **idempotency key on mutating CLI/HTTP calls**, which helps agents that retry; (c) a **published read-only board view / status badge**, which could be a static export of ticket's mirror; (d) a bounded **`wait <id> <state> --timeout`** primitive, so agents stop polling, a recurring bug class in AK's issue tracker.
- AK's state-drift bug history argues for keeping ticket's state transitions explicit and local rather than inferred from remote events (idea #7 should stay opt-in).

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
- Refresh 2026-11-14: GitHub API (`repos/saltbo/agent-kanban`, releases, tags, commits since 2026-08-28, search/issues), npm registry (`npm view agent-kanban`), fresh shallow clone at /Users/boyd/wip/ticket/research/agent-kanban (README.md, VERSION, package.json, docs/product-principles.md, docs/adr/0004, 0009, docs/operations/v1-to-v2-upgrade.md, spec/*.feature). Issue #280: https://github.com/saltbo/agent-kanban/issues/280
