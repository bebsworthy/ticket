# KaibanJS — research report

- **Status line** (verified 2026-11-14 via GitHub API + npm): https://github.com/kaiban-ai/KaibanJS · MIT (© 2024 AI Champions) · TypeScript/JavaScript library (framework-agnostic; React/Vue/Angular/Next/Node) · **1,486 stars (was 1,473) / 160 forks (was 157) / 68 open issues + 11 open PRs** (GitHub's combined count is 79, vs 77 in Aug) · last push/commit still **2026-05-15** (npm `kaibanjs@0.24.2`; the latest GitHub Release object is v0.24.1, 2026-05-01) · **about 6 months without a commit: dormant, not archived.** · install: `npm i kaibanjs` or `npx kaibanjs@latest init`

## What it is

"The JavaScript Framework for Building Multi-Agent Systems" — a **code-first DSL** (Team / Agent / Task) inspired by kanban methodology: "it's like Trello or Asana, but for AI Agents and humans." Unlike Cline Kanban (a board app that agents drive), KaibanJS is a **library you embed in an app**: agents execute tasks in-process (via LangChain), and the "board" is an observability layer — a hosted/hostable Kaiban Board UI plus a Redux-style store your own components can bind to. A separate hosted Playground lives at kaibanjs.com/playground; the board UI itself is **not** in the OSS repo — the repo is the headless engine + packages.

## Data model & core concepts

Three primitives (README + `src/`):

```js
const developer = new Agent({ name, role, goal, background, llmConfig: {provider, model, apiKey}, tools: [tavily] });
const uiTask   = new Task({ description: 'Develop the main interface', agent: developer, externalValidation: true });
const devTeam  = new Team({ name: 'Dev Team', agents: [developer], tasks: [uiTask], inputs: {...} });
devTeam.start();
```

- **Agent**: role/goal/background prompt scaffold + optional `llmConfig` (multi-provider: OpenAI, Anthropic, Google, …) + LangChainJS-compatible tools.
- **Task**: `description` with **`{taskResult:taskN}` interpolation** — results of upstream tasks (resolved by task order in the team) are spliced into downstream descriptions, which is how chaining/dependencies work.
- **Team**: the workflow container; `team.start()` runs the loop. Workflow-level statuses: `src/utils/enums.ts` has `WORKFLOW_STATUS_enum` incl. `RUNNING`, `COMPLETED`, `ERRORED`, plus pause/resume.
- **Task statuses** (`TASK_STATUS_enum`, verified in `src/utils/enums.ts`): `TODO, DOING, BLOCKED, PAUSED, RESUMED, REVISE, DONE, AWAITING_VALIDATION, VALIDATED, ABORTED`. Human-in-the-loop is built in: tasks flagged for external validation park at `AWAITING_VALIDATION` until a human validates (`src/stores/taskStore.ts`).
- **Agent statuses** (`AGENT_STATUS_enum`): a granular ReAct lifecycle **derived from LangChain callbacks** — `THINKING, THOUGHT, EXECUTING_ACTION, USING_TOOL, OBSERVATION, FINAL_ANSWER, MAX_ITERATIONS_ERROR, DECIDED_TO_BLOCK_TASK, SELF_QUESTION, …`.
- State lives in **Zustand/Redux-style stores** (`src/stores/`: teamStore, taskStore, agentStore, workflowLoopStore, workflowDrivenAgentStore) — the board UI is just a subscriber.

## Human UX — features & delight

- **Kaiban Board**: a Trello-like live view where task cards move TODO → DOING → DONE as agents work, "replacing console logs with visual, shareable workflows" — pitched at showing clients/stakeholders agent progress in real time.
- **Watch, don't drive**: the human's role is observer + validator. You bind React components to team state (`team.useStore()` / `useTeamStore`) to render statuses, or watch the hosted board.
- Playground on the website for trying teams without install; `npx kaibanjs init` scaffolds a local project (`npm run kaiban` serves the board locally).
- Programmatic observability: subscribe to `workflowLogs` for per-task duration, `llmUsageStats` (tokens), and `costDetails` (USD) — cost-awareness surfaced per task/agent (README §stats, verified around line 492).

## Agent / AI integration (how the board drives agents)

- **Code drives agents; agents drive the board.** Execution is in-process: the Team loop runs a ReAct-style agentic loop per task through LangChain, with statuses/deps updated in the store; any UI (or OTel exporter) subscribes.
- **`@kaibanjs/workflow`** (`packages/workflow/`): a newer type-safe workflow engine — `createStep`/`createWorkflow` with Zod input/output schemas, sequential/parallel/conditional/loop patterns, suspend/resume, `ReadableStream` streaming, Zustand state, nested workflows.
- **External coding agents** (`src/agents/externalCodingAgent.ts` + `playground/external-coding-agents/`): convergence with Cline Kanban — an `ExternalCodingAgent` **delegates a Task to Claude Code, OpenCode, or Codex CLIs**, with first-class control options: `allowedTools`, `permissionMode`, `maxTurns`, **`maxBudgetUsd`**, Codex sandbox policy (`read-only`/`workspace-write`/`danger-full-access`), and a `mock` backend for tests. Each task = one CLI invocation; `{taskResult:task1}` chains outputs between CLI agents.
- **`@kaibanjs/opentelemetry`**: maps task execution to OTel spans (task span + nested "agent thinking" spans), `kaiban.llm.*` semantic conventions, configurable sampling, OTLP/console exporters verified against SigNoz, Langfuse, Phoenix, Braintrust, Dash0.
- Tools: "supports all LangchainJS-compatible tools" (Tavily example); integrations with React/Vue/Angular/Next/Node; deployment "without vendor lock-in."

## Ops & architecture notes

- Pure library: `npm i kaibanjs`, ESM + CJS + UMD bundles via rollup; browser and Node compatible. Tests: Jest with mocked-LLM-apis mode (`TEST_ENV=mocked-llm-apis`) so CI runs without API keys.
- Monorepo packages: `kaibanjs` (core), `@kaibanjs/tools`, `@kaibanjs/workflow`, `@kaibanjs/opentelemetry`, `openclaw-plugin`; `xscripts/` holds the `kaibanjs` CLI (project init).
- State: in-memory Zustand stores per team — **no persistence layer of its own**; durable history is the app's job. Telemetry: PostHog usage telemetry in core (`src/utils/telemetry.ts`).
- No server/database: it's embedded in *your* app; contrast with Cline Kanban's standalone local server. Health note: core untouched since 2026-05-15 (v0.24.2). *Correction (Nov 2026):* the workflow and opentelemetry packages are not "recent energy" either. npm shows `@kaibanjs/workflow@0.1.7` last modified 2025-12-11, `@kaibanjs/opentelemetry@0.1.1` 2025-10-24 and `@kaibanjs/tools@0.8.0` 2025-07-03. The newest code in the repo is the Codex external-coding-agent backend (#285, 2026-05-15).

## Ideas worth stealing for `ticket` (ranked 1–8)

1. **Human-validation gate status** (`AWAITING_VALIDATION` → `VALIDATED`): a first-class "agent finished, needs human sign-off" state distinct from done. Why: `ticket` is a human–agent collaboration tracker; a validation gate makes "agent claims done" vs "human accepted done" explicit in CLI, mirror, and UI. [trivial]
2. **Granular agent-activity status per task derived from lifecycle events** (thinking / using tool / observing / final answer). KaibanJS derives it from LLM callbacks; `ticket serve` could derive the equivalent from agent hook/MCP events and render it on the card — the single biggest "watch agents work" UX win. [moderate]
3. **Per-task cost/token metadata** (`llmUsageStats`, `costDetails` in the log stream): record tokens/cost per task as structured metadata + a board-column aggregate. Why: cheap field in SQLite, immediately useful when agents do the work. [moderate]
4. **`{taskResult:taskN}` output interpolation for dependent tasks**: downstream task bodies splicing upstream results by reference. Why: `ticket` already has dependencies; letting a task template reference upstream outputs makes decomposed work self-wiring for agents. [trivial]
5. **First-class "external coding agent" driver options as task fields** (`maxBudgetUsd`, `maxTurns`, sandbox/permission mode): budget and blast-radius caps *on the card*, not buried in agent config. Why: a local tracker is the natural place to store and enforce per-task agent limits. [moderate]
6. **Store-subscription observability model**: one log stream (`workflowLogs`) that both the UI and external exporters consume. Why: `ticket`'s embedded web UI could subscribe to the same event feed its CLI emits — one source of truth for board, logs, and audits. [moderate]
7. **OTLP export of task-execution spans** (task span + nested agent spans, `kaiban.llm.*`-style attributes). Why: orgs running many `ticket` instances could pipe task timelines into existing observability stacks; fits a single binary via an optional exporter. [hard]
8. **Code-as-DSL workflow definition** (typed Team/Agent/Task objects, Zod-validated step I/O): `ticket` won't embed a JS engine, but a declarative project file (TOML/markdown templates defining task archetypes with dependencies and validation gates) captures the same "workflow as reviewed artifact" idea git-friendly. [hard]

## Changes since Aug 2026 (refreshed 2026-11-14)

- **No code, releases or npm publishes since 2026-05-15.** The default branch's last commits are `0.24.2` and `External coding codex (#285)`, both on 2026-05-15. `gh release list` still shows v0.24.1 as the latest GitHub Release.
- **Inbound activity only.** One new issue ([#289](https://github.com/kaiban-ai/KaibanJS/issues/289), 2026-09-01, an MCP research example) and two unreviewed third-party PRs: [#291](https://github.com/kaiban-ai/KaibanJS/pull/291) (an "Agent Guild" endpoint/passport tool, 2026-09-12) and [#292](https://github.com/kaiban-ai/KaibanJS/pull/292) (LinkupSearch tool, 2026-09-28). Neither has been merged.
- **Numbers:** stars +13, forks +3, open issues+PRs 77→79.
- **Web:** a search found no 2026 announcements, blog posts or release notes, only directory listings (e.g. https://creati.ai/ai-tools/kaibanjs/). **Unverified:** whether the hosted kaibanjs.com board/playground is still maintained.
- **Health verdict:** stalled. Treat it as a reference design, not a moving competitor.

## Most-requested features (GitHub issues)

Engagement is low: only 20 issues have any reactions, and the maximum is 4 👍. The top asks, all from 2024 to early 2025:

| # | 👍 | Ask | Status |
|---|---|---|---|
| [#34](https://github.com/kaiban-ai/KaibanJS/issues/34) | 4 | Sophisticated memory system for agents | open |
| [#154](https://github.com/kaiban-ai/KaibanJS/issues/154) | 3 | "Manager" agent that evaluates tasks and gives feedback | open |
| [#204](https://github.com/kaiban-ai/KaibanJS/issues/204) | 3 | Clarify and improve the task execution model and docs | open |
| [#153](https://github.com/kaiban-ai/KaibanJS/issues/153) | 2 | Task chaining + multi-agent conversations with shared memory | open |
| [#164](https://github.com/kaiban-ai/KaibanJS/issues/164) | 2 | A tool that lets agents create tasks and manage the board | open |
| [#128](https://github.com/kaiban-ai/KaibanJS/issues/128) | 0 (5 comments) | Persistence layer for agent orchestration | open |

Also notable: [#155](https://github.com/kaiban-ai/KaibanJS/issues/155) (5 comments, view/download final results in multiple formats, open) and [#138](https://github.com/kaiban-ai/KaibanJS/issues/138) (TypeScript migration, 4 👍, closed/done). The two persistent themes are **memory/persistence** and **agents managing the board themselves**. ticket already ships both: durable SQLite, and a CLI that agents drive.

## Implications for ticket (Nov 2026 delta)

- KaibanJS has dropped out as an active competitor. Its ideas (validation gate, per-task cost, `{taskResult}` chaining, external-coding-agent budget caps) are still worth stealing, but there is no need to track it closely. Consider re-checking only when a release appears.
- Its top user asks (#128 persistence, #34 memory, #164 agents managing the board) are things ticket gets from its architecture. That is a useful positioning line: "the durable board KaibanJS users asked for".

## Sources (URLs + local cloned file paths verified)

- https://www.kaibanjs.com/ (DSL, board, statuses, integrations, install)
- https://github.com/kaiban-ai/KaibanJS (README: primitives, Kaiban Board, playground, stats API)
- https://www.kaibanjs.com/playground (hosted board reference; linked from README line 51)
- Cloned repo (shallow): `/Users/boyd/wip/ticket/research/kaibanjs`
  - `package.json` (name `kaibanjs`, v0.24.2, ESM/CJS exports) · `LICENSE` (MIT)
  - `src/utils/enums.ts` (full TASK_STATUS/AGENT_STATUS/WORKFLOW enums — verified)
  - `src/stores/taskStore.ts` (`AWAITING_VALIDATION` flow) · `src/stores/` layout (Zustand-style stores)
  - `src/agents/externalCodingAgent.ts` + `playground/external-coding-agents/README.md` (Claude Code/OpenCode/Codex delegation, budget/sandbox options, `{taskResult:taskN}` chaining)
  - `packages/opentelemetry/README.md` (OTel span mapping, exporters) · `packages/workflow/README.md` (type-safe workflow engine)
- GitHub API: `api.github.com/repos/kaiban-ai/KaibanJS` (1473 stars, MIT, pushed 2026-05-15)
- Refresh 2026-11-14: GitHub API (`repos/kaiban-ai/KaibanJS`, commits, releases, search/issues sorted by reactions and comments), npm registry (`kaibanjs`, `@kaibanjs/workflow`, `@kaibanjs/opentelemetry`, `@kaibanjs/tools`), WebSearch "KaibanJS 2026" (no news found)
