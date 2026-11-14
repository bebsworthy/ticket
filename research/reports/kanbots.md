# KanBots — research report

- **Status line** (verified 2026-11-14 via GitHub API + npm): https://github.com/leodavinci1/kanbots · MIT (LICENSE verified in clone) · TypeScript pnpm monorepo: Electron desktop shell, React 19 + Vite 6 UI, better-sqlite3, tsup; packaged per-platform with electron-builder; npx launcher (in repo, never published to npm) · **622 stars (599 on 2026-08-28), 57 forks (53), 8 open issues+PRs (5 issues / 3 PRs; was 6)**; created 2026-04-25, last commit **still** 2026-05-25, latest release still v1.2.0 (2026-05-25). **Development has been stalled for ~6 months; dormant/abandoned in practice.** The maintainer last commented in May, and community PRs from June (#26 "Ready to go" auto-dispatch, #27 "Auto review" pipeline) were closed unmerged on 2026-06-24, and two Nov 2026 fix PRs (#29, #30) sit unreviewed (last push coincides with the v1.2.0 release and a commit titled "Fix/cloud only rail quietness (#23)", suggesting work moved to the private cloud product) · install: ~~`npx kanbots`~~ **broken — the `kanbots` package does not exist on npm** (`npm view kanbots` → 404, 2026-11-14; issue #24 "npm package missing", unanswered since 2026-05-25), so in practice it is GitHub Releases download, unsigned .dmg/AppImage/NSIS installers, or `pnpm desktop` from source. **VERIFIED**, with one nuance: the "collaborative cloud view" in the brief is NOT part of this OSS repo — it is KanBots Cloud, a separate hosted per-seat product ($19/seat/month) announced on kanbots.dev; the repo contains only stubs for it (`@kanbots/cloud-client`, empty `sync_state`/`cloud_account` tables "for the future cloud edition").

## What it is

KanBots is a local-first Electron desktop app: "a kanban board that runs 11 agent CLIs in parallel. Drop a folder. Get a board." You point it at any folder containing a git repo; it creates a `.kanbots/` directory (SQLite db + config + worktrees) and gives you a five-column board (Backlog → Done) plus an Inbox for unlabeled cards. Each card can be dispatched to an AI coding agent CLI — Claude Code, Codex, Gemini, Cursor, Copilot, Amp, OpenCode, Droid, CCR, Qwen, or any ACP-compatible CLI — with every run isolated in its own git worktree. Autopilot modes let personas split tasks, run them in parallel slots, and check their own work unattended.

Positioning from kanbots.dev: "Two products on purpose" — the MIT desktop OSS edition ($0, pay-what-you-can donations, no account, no telemetry) for solo use, and KanBots Cloud (hosted, multi-user, $19/seat/month) for teams, with real-time presence, collaborative card editing, cross-device sync, assignment notifications, org cost rollups, Slack notifications, and Enterprise SSO/SCIM, audit log, REST API + PATs, webhooks, and a managed GitHub App. The pitch: "Every Cloud-only feature requires either another person or another device… OSS is what one person does on their machine; Cloud is what a team does together." The brief's "collaborative cloud view" therefore maps to the companion cloud service, not the desktop app under review. Featured on Hacker News per the site header.

## Data model & core concepts

Everything lives in `.kanbots/db.sqlite` (better-sqlite3, 19 numbered idempotent migrations). Key tables (docs/architecture.md):

- **`local_issues`** — issues for local-mode workspaces.
- **`cards`** — UI state per issue: status, agent state, decision payload (the pending question + options when a run is paused).
- **`threads` / `messages`** — per-issue conversation threads.
- **`agent_runs`** — one row per agent CLI invocation (model, elapsed, tokens, cost, stop reason).
- **`agent_events`** — every streamed event (text, tool_use, tool_result, decision, result) persisted for replay.
- **`autopilot_sessions`** — orchestration state: personas roster, cycle index, parallel slots, session budget, child runs.
- **`providers`** — agent CLI configs + encrypted API keys.
- **`promotions`** — audit trail for worktree → branch/PR promotions.
- **`sentry_config` / `sentry_imports`** — error-tracker integration.
- **`sync_state` / `cloud_account`** — per-table sync metadata and account stubs, empty in the local edition.
- **IssueSource contract** (`@kanbots/core`): two swappable backends — `local` (SQLite) and `github` (REST via Octokit, personal PAT; column moves mirrored as `status:*` label edits).
- **Workspace config** (`.kanbots/config.json`): mode, defaults, per-run/per-session USD cost budgets, containment mode, check-command overrides.
- Nothing is written outside `.kanbots/` and its worktrees — a deliberately tight blast radius.

## Human UX — features & delight

- **Live agent thread**: every `tool_use`/`tool_result` streams into the issue detail as it happens; the UI replays from the `agent_events` table on reconnect, so the thread survives an app reload.
- **Decision prompts you actually answer**: when the agent asks a question the run pauses, the card shows `awaiting` state with a numbered-options prompt ("How should I handle iOS HEIC files? 1 Convert in browser 2 Convert on server 3 Reject HEIC"); click an option (or edit-and-resubmit, or reply with slash commands `/spec`, `/review`, `/split`) and the run continues. Decisions persist on the card, so closing the app mid-decision is safe.
- **Branch preview**: one click starts the worktree's dev server and gives you a live URL — review agent output as a running app, not just a diff.
- **Promote / draft PR / discard**: land a worktree as a real commit on your branch, open a draft PR (GitHub mode), reveal the worktree in the file manager, or throw it away. Promotion is always an explicit human step.
- **Cost meters everywhere**: per-run/per-card/per-project USD rollups updating live ("$1.06 today" in the site mock); per-run and per-session caps stop runs with `stopReason: 'cost-budget'`.
- **Autopilot**: `feature-dev` (persona roster round-robined across up to 4 parallel slots, backlog evolves as agents file subtasks) and `qa` (runs typecheck/tests/lint/build/e2e, optionally watches a live dev server, dispatches fix runs on failures). Session history is browsable; one button stops the whole tree.
- **Sentry import**: auto-pulls error groups onto the board as triage cards; one click hands one to an agent.
- **Drag-and-drop board** (@dnd-kit), rate-limit cooldown banners that queue dispatches, standalone chat conversations, built-in + custom personas (named system-prompt snippets: PM, Senior Engineer, UX Designer, Growth Lead, Reliability Engineer…), a recipe library, zero telemetry.
- Rough edges, honestly noted: macOS/Windows builds are unsigned (Gatekeeper/SmartScreen warnings; a curl|bash installer works around quarantine; the maintainer said the fix would need a $99 Apple Developer account, #6), the npx launcher was never published to npm (#24), and the project has been dormant since May 2026 (still true 2026-11-14).

## Agent / AI integration

- **One `AgentCliAdapter` interface** hides 11 CLIs: argument construction, NDJSON stream parsing, decision plumbing, resume flags. Dispatch spawns `claude -p --output-format stream-json --permission-mode bypassPermissions …` or `codex exec` as a detached process group (SIGTERM→SIGKILL escalation); anything ACP-compatible works over stdio. Each CLI reuses its own existing auth — "you don't sign into kanbots."
- **Worktree containment**: per run, `git worktree add` at `.kanbots/worktrees/issue-<n>-<runId>/` branched as `kanbots/issue-<n>-<runId>`; an identity file (`.kanbots-identity.json`) recovers orphaned runs; a **pre-push hook exits non-zero so agents can never push** — "Promotion is the only path through which agent commits reach your real branches."
- **Path containment modes**: the dispatcher watches every `tool_use` target path against the worktree root — `off` / `warn` (default, logged) / `pause` (run halts with a decision prompt to allow or stop).
- **Session resume**: each run's CLI session id is persisted; resuming spawns with `--resume <sessionId>` so context is reused without re-sending history.
- **Event grammar**: stream lines classify as `text | tool_use | tool_result | session | decision | result | rate_limit | parse_error`; rate limits trigger a cooldown broadcast that queues new dispatches.
- **Autopilot as agent-of-agents**: slots atomically claim the next persona from a round-robin counter; personas can split the parent issue into child cards that later cycles execute — "Personas spawn personas." Effort levels (`low`→`max`) map to model choice and tool budget. QA autopilot closes the loop from failing check → derived child issue → fix run → re-check.
- **MCP server**: `kanbots-mcp-server` (stdio) exposes the whole board over Model Context Protocol, so Cursor, Claude Desktop, or any MCP client can read/modify it; a local-only bearer-token HTTP tool bridge connects the stdio process to in-Electron handlers.

## Ops & architecture notes

- **No HTTP server for the app itself**: renderer → main communication is entirely Electron IPC (`window.kanbots.invoke('issues:list')` / `.subscribe(...)`); the only HTTP is a 127.0.0.1 random-port tool bridge that lets the out-of-process MCP stdio server reach handlers living inside Electron. `@kanbots/api` is the central hub (handlers, agent supervisor, `bridge.ts` channel types).
- **Packages**: `core` (types, GitHub client, IssueSource), `local-store` (SQLite + migrations + repos), `llm` (provider catalogue/adapters), `dispatcher` (spawn/stream/worktree/containment), `api`, `mcp`, `web`, `desktop`, `bridge`, `cli` (npx launcher), `cloud-client` (dormant typed client for the Kanbots Cloud v1 API — orgs/projects/cards/runs/comments/attachments/promotions).
- **Packaging reality**: better-sqlite3 must be rebuilt against Electron's ABI (`ensure:native`), so cross-host packaging is unsupported; electron-builder covers dmg/zip (arm64+x64), AppImage/tar.xz, NSIS.
- **State management**: no Redux/Zustand — component-local hooks; anything persistent goes through IPC into SQLite.
- **Activity caveat**: repo created April 2026, fast start to 599 stars, then silent since 2026-05-25; roadmap risk for anyone adopting it now (the cloud product is being built outside this repo).

## Changes since Aug 2026 (refreshed 2026-11-14)

- **Nothing shipped.** No commits, releases or tags since 2026-05-25 (`gh api repos/leodavinci1/kanbots` pushed_at 2026-05-25; `gh release list` latest v1.2.0). No forks, no successors: the 7 forks pushed after June all have 0 stars (`dragon4chen`, `tvanroo`, `felipetruman`, …). `dragon4chen` sent its fixes upstream as PRs #29/#30 (2026-11-08), which are unreviewed.
- **Community work rejected or ignored.** `viz-A-viz` contributed "Ready to go" (auto-dispatch todo cards up to a concurrency limit, PR #26) and "Auto review" (reviewer + fix agent pipeline, PR #27). Both were closed unmerged on 2026-06-24 without public comment. PR #25 (codex: chat rail/CLI provider fixes) has been open since 2026-05-25.
- **Install path is broken.** `npx kanbots` 404s on npm (#24, confirmed by a second user 2026-06-03; `npm view kanbots` → 404 on 2026-11-14). The macOS "damaged" Gatekeeper error (#6) is still open. Its workaround is `xattr`, or the `curl … | bash` script on kanbots.dev.
- **The Cloud product looks stalled too.** #28 (2026-07-02) reports the website's Clerk sign-up is broken, which "keeps me from being able to sign up to a paid plan". It is unanswered. kanbots.dev (fetched 2026-11-14) still advertises Cloud at $19/seat/month ($190/yr) and shows "v1.0" in the footer, with no dated news. Whether Cloud is operational is **unverified**.
- **Numbers**: stars 599 → 622 (+23 in ~11 weeks), forks 53 → 57. The repo still describes itself as "each task is either a Claude Code or Codex agent", which is narrower than the README's 11-CLI claim.

## Most-requested features (GitHub issues)

Only 10 issues exist in total (5 open, 5 closed), Discussions are disabled, and only one issue has any 👍 (`gh issue list -R leodavinci1/kanbots --state all`, 2026-11-14). That is too little signal for real rankings. Below are all user-filed asks, plus the community PRs that are the clearest feature signal.

| # | 👍 | Comments | Ask | Status |
|---|---|---|---|---|
| [#6](https://github.com/leodavinci1/kanbots/issues/6) | 10 | 1 | macOS: app is "damaged and can't be opened" (signed/notarized builds) | Open, workaround only |
| [#7](https://github.com/leodavinci1/kanbots/issues/7) | 0 | 3 | Use the local Claude Code install/settings with a custom endpoint (GLM/Z.ai) instead of requiring Claude Pro/Max | Open; maintainer asked for details 2026-05-23, then silence |
| [#24](https://github.com/leodavinci1/kanbots/issues/24) | 0 | 1 | `npx kanbots` doesn't exist on npm | Open |
| [#18](https://github.com/leodavinci1/kanbots/issues/18) | 0 | 2 | `spawn claude ENOENT` (CLI discovery/PATH) | Open |
| [#28](https://github.com/leodavinci1/kanbots/issues/28) | 0 | 0 | Website sign-up (Clerk) broken, so you can't buy Cloud | Open |
| [#4](https://github.com/leodavinci1/kanbots/issues/4) / [#3](https://github.com/leodavinci1/kanbots/issues/3) | 0 | 1 | How to configure the AI provider (API keys, multi-provider, empty state) | Closed |
| [PR #26](https://github.com/leodavinci1/kanbots/pull/26) | – | – | "Ready to go": auto-dispatch `status:todo` cards on a timer up to N concurrent | Closed unmerged 2026-06-24 |
| [PR #27](https://github.com/leodavinci1/kanbots/pull/27) | – | – | "Auto review": reviewer agent + fix agent for cards in Review | Closed unmerged 2026-06-24 |

**Themes**
1. **Install/distribution friction** (#6, #24, #5). Unsigned Electron plus a missing npm package is the top complaint.
2. **Bring-your-own model/CLI config** (#7, #18, #3, #4).
3. **Hands-off pipelines** (PRs #26/#27: auto-dispatch with a concurrency cap, auto-review).

## Implications for ticket (delta, 2026-11-14)

- **Treat KanBots as a dead competitor and a pattern library.** Its decision-prompt UX (idea #1) is still the best human-in-the-loop design in this set, and nobody is shipping it now. That makes `ticket`'s questions loop more distinctive, not less.
- **Distribution is a feature.** KanBots' top-voted issue is "can't open the app", and its one-command install was never published. `ticket`'s single static binary with no Electron, no signing dance and no npm launcher already avoids the failure that hurt KanBots most. Keep install friction-free and test it on every release (a checksummed binary plus a tap/cargo install path).
- **Concurrency-capped auto-dispatch and auto-review** (PRs #26/#27) are what users built for themselves. For `ticket`, the tracker-side equivalent is a `ready` query plus a WIP limit, so an external agent runner can pull work without the tracker running agents.

## Ideas worth stealing for `ticket` (ranked 1–8 each; effort for a local-first single-binary Rust tracker with embedded web UI)

1. **Decision prompts that pause the run and surface numbered options as a card.** The single best human-in-the-loop pattern found in this benchmark: the agent stops, the question + options become durable board state, one click resumes the run. For ticket's server this maps to a task state (`awaiting_input`) plus a decision payload the web UI renders and a stdin/CLI channel to answer through. [moderate]
2. **Per-run git worktree isolation + a pre-push hook that blocks agent pushes.** "Promotion is the only path to a real branch" is exactly the containment guarantee a task tracker wants when agents act on tickets; ticket already lives in git and could hang worktree/branch metadata off tasks cheaply. [moderate]
3. **Persisted event streams with replay-on-reconnect (`agent_events` + UI replay).** An append-only event log per agent action gives ticket a durable audit trail and makes the embedded web UI resilient (SSE that replays from the DB rather than a buffer) — a natural extension of the existing store. [moderate]
4. **Live cost accounting per run/card with hard USD budgets that stop runs.** Cost as a first-class field on work (not an afterthought in logs), with per-run and per-session caps enforced by the dispatcher, is high-value ops hygiene for any agent-dispatching tool. [moderate]
5. **One-directory blast radius (`.kanbots/` holds db + config + worktrees + staging, "nothing written outside").** KanBots' promise that uninstalling is `rm -rf .kanbots` is a trust feature; ticket's `.ticket/` + mirror already leans this way — extending it to all runtime state (worktrees, caches, staging) keeps that promise absolute. [trivial]
6. **Containment modes (`off`/`warn`/`pause`) on out-of-scope file edits.** Watching agent tool-use paths and escalating violations to a human decision is cheap policy machinery with big safety payoff for agent-operated boards. [hard] (requires observing agent file operations, which ticket the tracker doesn't currently do — a `ticket` supervisor feature, not a board feature)
7. **Swappable `IssueSource` contract (local SQLite ↔ GitHub issues with `status:*` label mirroring).** The same board over either backend mirrors ticket's own markdown-mirror philosophy; a GitHub adapter for ticket tasks would let agents using GitHub Issues interoperate without abandoning local-first storage. [moderate]
8. **Error-tracker import → triage cards (Sentry integration).** Auto-pulling production error groups onto the board as pre-seeded tasks, ready to hand to an agent, turns the tracker into the intake for operational work; ticket could do the same against any JSON error feed. [moderate]

(Honorable mention, not ranked: autopilot's persona round-robin with self-splitting backlogs is the most ambitious orchestration idea here, but it presumes ticket dispatches agents itself — [hard] and a product-scope change.)

## Sources (URLs + local cloned file paths you verified)

- https://github.com/leodavinci1/kanbots (repo; GitHub API: 599 stars, MIT, TypeScript, created 2026-04-25, pushed 2026-05-25, release v1.2.0 2026-05-25)
- Refresh 2026-11-14: `gh api repos/leodavinci1/kanbots` (622 stars, 57 forks, 8 open issues+PRs, pushed 2026-05-25); `gh issue list/pr list --state all`; https://github.com/leodavinci1/kanbots/issues/6, /issues/7, /issues/24, /issues/28, /pull/26, /pull/27, /pull/29, /pull/30; `npm view kanbots` (404); https://www.kanbots.dev/ re-fetched 2026-11-14 (Cloud $19/seat/mo or $190/yr, footer v1.0, no dated news)
- https://www.kanbots.dev/ (official site — fetched 2026-08-28: OSS vs Cloud split, $19/seat cloud feature list, 11 CLIs, "0 telemetry", Hacker News badge)
- https://ai-tldr.dev/releases/leodavinci1-kanbots/ (third-party release summary, corroborating desktop-app framing)
- /Users/boyd/wip/ticket/research/kanbots/README.md — product pitch, 11 agent table, install, `.kanbots/` layout, autopilot overview, package table
- /Users/boyd/wip/ticket/research/kanbots/docs/architecture.md — process model, IPC bridge channels, SQLite tables (incl. `sync_state`/`cloud_account` cloud stubs), tool bridge, build pipeline
- /Users/boyd/wip/ticket/research/kanbots/docs/agents.md — AgentCliAdapter, worktree lifecycle, stream event grammar, decision prompts, containment, cost budgets, autopilot, personas, promotion
- /Users/boyd/wip/ticket/research/kanbots/packages/cloud-client/src/types.ts, http.ts, index.ts, package.json — Kanbots Cloud v1 API client (orgs/tiers/roles), confirming cloud is a separate product
- /Users/boyd/wip/ticket/research/kanbots/LICENSE — MIT text; /Users/boyd/wip/ticket/research/kanbots/package.json — monorepo metadata
- Cloned at /Users/boyd/wip/ticket/research/kanbots (shallow, read-only; nothing executed, no installs)
