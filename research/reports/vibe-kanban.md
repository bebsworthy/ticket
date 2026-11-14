# Vibe Kanban — research report

- **Status line** (verified 2026-11-14 via GitHub API + npm): https://github.com/BloopAI/vibe-kanban · Apache-2.0 · Rust workspace (axum + SQLx/SQLite) + React 19/TS pnpm monorepo (Vite, TanStack Router/Query, Radix, Lexical, xterm.js) · **28,688 stars (was ~27.9k on 2026-08-28), 3,063 forks (3.0k), 536 open issues+PRs (383 issues / 153 PRs)**, last push 2026-11-12; latest GitHub release still v0.1.44 (2026-04-24) but **npm `vibe-kanban@0.1.45` shipped 2026-09-19** with no GitHub release · not archived — **shutdown announced April 10, 2026; after a dead May–mid-Sep (0 commits), maintenance resumed 2026-09-15, led by a BloopAI-affiliated maintainer (`anastasiya1155`, GitHub company @BloopAI) plus outside contributors. Since v0.1.44 the Kanban board/issues UI is retired to an export-only page — what remains is the workspaces/agent-orchestrator half** · install: `npx vibe-kanban` (npm CLI downloads a prebuilt Rust binary; also Tauri desktop bundle, Docker self-host)

## What it is

A kanban board whose cards you hand to coding agents. You plan work as issues on a board; when ready, you create a **workspace** — a git worktree + branch where an agent (Claude Code, Codex, Gemini CLI, Copilot, Amp, Cursor Agent, Qwen Code, Droid, OpenCode — `crates/executors/src/executors/mod.rs`, enum `CodingAgent`) runs in a real terminal, streaming its conversation into a chat UI. You review the live diff, leave inline comments that get fed back to the agent, then push/create a PR (`gh pr create`) without leaving the app. V1 (2025) was local-first "task attempts"; the 0.1 "cloud update" (Dec 2025) turned it into a **collaborative issue tracker** (issues, assignees, comments, orgs, ElectricSQL sync) with local agent execution — and the April 2026 sunset killed the hosted half and, in v0.1.44, also retired the board UI to an export-only page. What ships today is the local workspace/agent orchestrator. The board code is still a strong blueprint, but it is no longer a live product (see Changes since Aug 2026).

**Repo matches the description** with caveats: (1) it now calls cards "issues" and workspaces, not "task attempts" (renamed in migration `20251216142123_refactor_task_attempts_to_workspaces_sessions.sql`); (2) the cloud-sync layer (`crates/remote/`, ElectricSQL) is dead weight post-sunset; (3) **correction (2026-11-14)**: the Aug report said "the local path is fully intact" — that is only true of *workspaces/sessions*. PR #3387 (in v0.1.44, 2026-04-24) "replaces the interactive Kanban experience with an export-only shutdown screen": project routes no longer mount the board, issue panels or project provider stack (https://github.com/BloopAI/vibe-kanban/pull/3387). The issue/board sections below describe the code that still exists in the tree (the MCP issue tools in `crates/mcp/src/task_server/tools/remote_issues.rs` etc. are still present), not a usable product surface.

## Data model & core concepts (tasks, attempts, projects, executors, statuses, worktrees)

- **Project** (`crates/db/src/models/project.rs`, `crates/api-types/src/project.rs`) — a git repo root (now **multi-repo**: `project_repositories` migration 20251209). Holds per-project scripts: setup / cleanup / dev-server / archive / copy-files (`20260107000000_move_scripts_to_repos.sql`).
- **Issue** (`crates/api-types/src/issue.rs:21`) — the card. UUID id + `issue_number` + `simple_id` (human ID like "PROJ-42"), `status_id` (FK to per-project status), `priority` enum (urgent/high/medium/low), `description` (markdown/rich text), `sort_order: f64` (fractional indexing for board ordering), `parent_issue_id` + `parent_issue_sort_order` (sub-issues), `start_date/target_date/completed_at`, `extension_metadata: json`. Tags, comments, reactions, assignees, followers, and **relationships** (blocking / related / has_duplicate — `issue_relationship.rs`) are junction tables.
- **Statuses are per-project custom rows**, not a global enum (`crates/api-types/src/project_status.rs`: `name`, `color`, `sort_order`, `hidden`). Columns are user-editable data.
- **Workspace** (née task attempt; `crates/db/src/models/workspace.rs`) — one isolated execution of (optionally) an issue: `task_id: Option<Uuid>` (workspaces can exist without an issue), `container_ref` (worktree path; originally a Docker container ref), `archived` flag, cached `files_changed/lines_added/lines_removed`. N workspaces per issue (`IssueWorkspacesSection.tsx` renders them as cards with live diff stats + PR links). Multi-repo → `workspace_repo` rows each with its own branch + target branch.
- **Session** (`crates/db/src/models/session.rs`) — one coding-agent thread inside a workspace: `executor: Option<String>` (which agent), `agent_working_dir`, name; N sessions per workspace (e.g. try Claude, then Codex on the same worktree). Each session run is an **execution process** (`execution_process.rs`: status running/completed/failed/killed, run_reason setup-script/coding-agent/cleanup-script/…) with logs in a separate `execution_process_logs` table, and parsed **coding agent turns** (`coding_agent_turn.rs` with a `seen: bool` "user has viewed this turn" flag — drives unread badges).
- **Executor** — pluggable agent adapter behind `#[enum_dispatch] CodingAgent` (`crates/executors/src/executors/mod.rs`). Each adapter knows how to spawn its CLI, inject MCP config, parse its JSONL stream into normalized conversation entries, expose slash commands, model selection (`model_selector.rs`), approvals, and follow-up sessions (`actions/coding_agent_follow_up.rs` carries `session_id` + optional `reset_to_message_id` for rewind-and-fork).
- **Worktree** — `crates/worktree-manager/src/worktree_manager.rs`: creates branch from a base branch + worktree under a per-project dir, with per-repo creation locks, orphan/expired-worktree cleanup (disable via `DISABLE_WORKTREE_CLEANUP`).

## Human UX — features & delight (be concrete)

> Note (2026-11-14): the **Board** and **Issue panel** bullets describe code that v0.1.44 un-mounted (PR #3387). Workspace view, diff review, terminal, preview, approvals and the PR flow are still live.

- **Board** (`packages/web-core/src/pages/kanban/`, `packages/ui/src/components/KanbanCardContent.tsx`): drag-and-drop columns via `@dnd-kit`, drop writes `status_id` (`KanbanContainer.tsx:717`). Card shows title, simple ID, priority icon, up to 2 tag chips (+N), assignee avatars, sub-issue/relationship indicators; filter dialog by status/priority/tag/assignee; bulk action bar for multi-select moves. List view alternative (`IssueListView.tsx`).
- **Issue panel** (`KanbanIssuePanelContainer.tsx`): description in a rich Lexical editor, comments with reactions, tags, assignees, sub-issues (drag to re-parent), relationships ("blocks"), and a **workspaces section** — every attempt listed with `+add/-remove` live line counts, run status, pending-approval badge, PR chips colored open/merged/closed (`IssueWorkspaceCard.tsx`), and one-click "start another attempt".
- **Workspace view** (`packages/web-core/src/pages/workspaces/`): tabbed chat / changes / logs / terminal / preview. Chat renders the agent's normalized stream (tool calls, thinking, todos) with **edit-and-retry of earlier messages**, queued follow-ups while the agent runs (`crates/services/src/services/queued_message.rs`), and **slash-command typeahead** that mirrors the agent's own CLI commands (`docs/workspaces/slash-commands.mdx`).
- **Diff review**: Changes panel with per-file tree, live diff while the agent works — filesystem watcher (`notify`) → JSON Patch pushed over WS (`crates/services/src/services/diff_stream.rs`), rendered with `@git-diff-view/react`/`@pierre/diffs`. **Inline comments on diff lines** (`CommentWidgetLine.tsx`, `ReviewCommentRenderer.tsx`) get sent to the agent as feedback; agent responses can render as PR-style review threads.
- **Terminal**: real xterm.js over a signed WebSocket to a shell inside the worktree (`crates/server/src/routes/terminal.rs`), resizable cols/rows.
- **Preview**: built-in browser iframe proxied to the project's dev-server port (`crates/server/src/routes/preview.rs` + `preview-proxy` crate) with devtools, inspect mode, device emulation (`PreviewBrowserContainer.tsx`, `useInspectModeStore.ts`).
- **Approvals & human-in-the-loop**: agent tool-approval and agent-asked-question requests block on a human click (`crates/executors/src/approvals.rs` trait: `create_tool_approval` / `wait_tool_approval` / question variants; UI `ChatApprovalCard.tsx`); unread badges from the `seen` flag on agent turns; `mark_seen` endpoint (`routes/workspaces/core.rs:186`).
- **PR flow**: create PR (draft option, AI-generated description) or attach an existing PR (`routes/workspaces/pr.rs`: `create_pr`, `attach_existing_pr`, `get_pr_comments`, `create_workspace_from_pr` — open a follow-up workspace *from a PR*); PR comment syncing via `gh` (`crates/git-host/src/github/cli.rs`); a PR monitor polls state (`services/pr_monitor.rs`).
- **Delight/polish**: raw-terminal logs view per process (`LogsContentContainer.tsx`), git panel for branch/commit/rebase ops incl. conflict resolution (`docs/core-features/resolving-rebase-conflicts.mdx`), editor deep-links (VS Code/Zed → worktree, incl. Remote-SSH URLs), notification bell with grouped notification types (`api-types/src/notification.rs`), MCP servers settings page with a "Popular servers" gallery incl. one-click "Vibe Kanban" self-connection, task templates, image attachments to prompts, i18n, light/dark.

## Agent / AI integration (MCP tools — list them by reading the source)

Vibe Kanban ships its own MCP server binary (`crates/mcp/src/bin/vibe_kanban_mcp.rs`, rmcp over stdio; launched via `npx vibe-kanban --mcp`). It is a **thin proxy**: tools call the local REST API via reqwest using a port file (`crates/mcp/src/task_server/tools/mod.rs:send_json`). Two tool routers (`tools/mod.rs:global_mode_router` / `orchestrator_mode_router`): **global** (for external clients / orchestrator agents managing the whole board) and **orchestrator** (scoped to the calling workspace; strips `list_workspaces`/`delete_workspace`).

Full tool list from `crates/mcp/src/task_server/tools/`:
- `context.rs` — `get_context`: current workspace/issue/project metadata (injected so the agent knows what card it's on).
- `remote_issues.rs` — `create_issue` (title/description/priority/parent), `list_issues` (filters: status, priority, tag, assignee, search, parent, sort), `get_issue`, **`update_issue`** (title/description/**status**), `list_issue_priorities`, `delete_issue`.
- `issue_tags.rs` — `list_tags`, `list_issue_tags`, `add_issue_tag`, `remove_issue_tag`.
- `issue_assignees.rs` — `list_issue_assignees`, `assign_issue`, `unassign_issue`.
- `issue_relationships.rs` — `create_issue_relationship`, `delete_issue_relationship`.
- `organizations.rs` — `list_organizations`, `list_org_members`; `remote_projects.rs` — `list_projects`; `repos.rs` — `list_repos`, `get_repo`, `update_setup_script`, `update_cleanup_script`, `update_dev_server_script`.
- `workspaces.rs` — `list_workspaces`, `update_workspace`, `delete_workspace`.
- `task_attempts.rs` — `start_workspace` ("Create a new workspace and start its first session"), `link_workspace_issue`.
- `sessions.rs` — `create_session`, `list_sessions`, `update_session`, **`run_session_prompt`** ("Run a coding agent turn in an existing session and return immediately"), `get_execution`.

**How the loop closes**: the board injects its own MCP server into every spawned agent's config (per-agent JSON merge logic in `CodingAgent::get_mcp_config`, `crates/executors/src/executors/mod.rs` — codex `mcp_servers`, amp `amp.mcpServers`, claude `mcpServers`, …). The agent therefore can `update_issue(status=...)` to move its card to Done, `create_issue` for discovered sub-work, `start_workspace`/`run_session_prompt` to spawn *other* agents on other cards — an **agent-orchestrating-agents** topology ("orchestrator mode" scopes a coordinator agent to its own workspace while it drives the board). Human oversight stays in the UI via approvals, unread badges, and the board itself.

## Ops & architecture notes

- **Single user-facing process, not single binary**: the npm CLI (`npx-cli/src/cli.ts`) downloads a prebuilt platform Rust binary from R2 and serves the React app — production embeds frontend assets (`local-deployment`), dev runs Vite separately. A Tauri desktop shell and a Dockerfile exist; `crates/remote/` (Postgres + ElectricSQL cloud sync, excluded from the workspace) is the sunset cloud half.
- **Backend**: axum 0.8 + SQLx **SQLite**, tokio; typed fan-out via an events service (`services/events/`) streaming JSON-Patch record updates over WebSockets; `ts-rs` generates `shared/types.ts` from Rust structs with a CI check (`generate-types:check`) — Rust is the single source of schema truth for the TS frontend.
- **Process supervision**: every agent run, setup/cleanup script is an `execution_process` row with captured logs (separate logs table), status lifecycle, and executor action metadata; worktree cleanup is refcounted/disabled-by-env.
- **Git via CLI, not libgit2** for the hot paths: `crates/git/src/cli.rs` shells out to `git` (`git2` is only a workspace dep); GitHub ops shell out to `gh` (`git-host/src/github/cli.rs`); Azure DevOps also supported (`git-host/src/azure/`).
- **Config versioning** with migrations between config file versions (`services/config/versions/v1..v5.rs`), analytics opt-out via empty build-time PostHog keys.
- Sunset mechanics worth noting: the README banner, a `ProjectSunsetPage.tsx`, and a data-export feature (`api-types/src/export.rs`) shipped in the same codebase — graceful-degradation pattern for killing a hosted tier.

## Changes since Aug 2026 (refreshed 2026-11-14)

- **No community fork took over; upstream revived instead.** Of the forks, the most-starred active one, `dexloom/vibe-kanban-indie` (74 stars, its own 0.2.x line), last pushed 2026-08-18; others (`SolomonFang/helios-kanban`, `rennf93/vibe-kanban`) are single digits (`gh api repos/BloopAI/vibe-kanban/forks?sort=stargazers`). Instead, commits resumed on `BloopAI/vibe-kanban` on 2026-09-15 after zero commits between 2026-04-24 and then: 21 commits / 21 merged PRs from 2026-08-28 to 2026-11-14, mostly by `anastasiya1155` (company @BloopAI), with fixes from outside contributors. The founder's "What would a community edition look like?" discussion (#3424, 13 comments, https://github.com/BloopAI/vibe-kanban/discussions/3424) did not produce a roadmap; the shutdown post still promises one "over the next few weeks" with no update (https://www.vibekanban.com/blog/shutdown, fetched 2026-11-14). The working model is now an issue-bounty style ("comment to take this, request review from @anastasiya1155" in #3499) plus a local CI script (`scripts/ci-local.sh`, PR #3484) so contributors can run checks without Actions.
- **v0.1.45 (npm only, 2026-09-19)**: pnpm audit fixes, IME-Enter fix (#3459), linear-time replay of stored sessions with heavy stderr (#3456; large Codex transcripts previously never loaded), SECURITY.md (#3448), TanStack router fix (#3464). No GitHub release object was cut.
- **Unreleased on main (Oct–Nov 2026)**:
  - **ACP registry**: "install and run agents from the ACP registry" in Settings → Agents, run via `npx` (PR #3489, 2026-11-10); model/reasoning/mode/permissions set over ACP with live Copilot model lists (#3496); Copilot fetched from the registry unpinned (#3497); in-app Copilot sign-in and a restored Sign-in button for Cursor/Codex (#3498). The direction is "any ACP agent", not hand-written adapters.
  - **Telemetry hard-off**: PostHog and Sentry disabled in code regardless of build keys (#3503, 2026-11-12), after #3482 reported that login re-enabled telemetry and identified users by email.
  - Copilot approval fixes (#3485, #3487), Rust nightly bump (#3495).
- **Open breakage**: Codex is blocked on macOS because the pinned 0.124.0 binary's signing certificate was revoked (#3499, "High priority", 2026-11-11; fix PR #3504 pending tester). The security contact addresses bounce (#3466).
- **Still not reversed**: the Kanban board stays retired (above). No commit since August touches the board; users in #3424 asked to "revert most of the changes made in 0.1.44".
- **Numbers**: stars 27,940 → 28,688 (+748 in ~11 weeks, slow but positive). New issues since 2026-08-28: 14 opened, 12 closed. That is low intake for a 28k-star repo, which suggests most users have moved on.

## Most-requested features (GitHub issues)

Query: `gh issue list --search "sort:reactions-+1-desc"` (open + closed), plus Discussions (107 total, enabled). Counts as of 2026-11-14.

| # | 👍 | Comments | Ask | Status |
|---|---|---|---|---|
| [#2687](https://github.com/BloopAI/vibe-kanban/issues/2687) | 33 | 39 | Bring back the old (pre-workspaces) UI | Closed **not planned** 2026-02-16 |
| [#1697](https://github.com/BloopAI/vibe-kanban/issues/1697) | 26 | 9 | Self-hosted GitLab support | Open |
| [#2730](https://github.com/BloopAI/vibe-kanban/issues/2730) | 15 | 0 | Personal Kanban view with the legacy one-drag UX | Open (moot: board retired) |
| [#2509](https://github.com/BloopAI/vibe-kanban/issues/2509) | 15 | 3 | "Please keep the Kanban board" (beta UI feedback) | Open (board retired anyway) |
| [#1946](https://github.com/BloopAI/vibe-kanban/issues/1946) | 14 | 13 | "Ralph Wiggum mode": agent loops/self-verifies until done | Open |
| [#3396](https://github.com/BloopAI/vibe-kanban/issues/3396) | 14 | 9 | Self-hosted projects/remote server + better export after shutdown | Open |
| [#1708](https://github.com/BloopAI/vibe-kanban/issues/1708) | 11 | 8 | Kiro CLI integration | Open (may be covered by the ACP registry, #3489; **unverified**) |
| [#1677](https://github.com/BloopAI/vibe-kanban/issues/1677) / [#479](https://github.com/BloopAI/vibe-kanban/issues/479) | 9 / 7 | 2 / 4 | Import/sync GitHub Issues as tasks | Open |
| [#765](https://github.com/BloopAI/vibe-kanban/issues/765) | 8 | 14 | Configurable automatic worktree cleanup | Open |
| [#1700](https://github.com/BloopAI/vibe-kanban/issues/1700) | 8 | 2 | Simple task dependencies / trigger on completion | Open |
| [#2365](https://github.com/BloopAI/vibe-kanban/issues/2365) | 8 | 1 | Support arbitrary ACP clients | Open, effectively addressed by #3489 (not closed) |
| [#3039](https://github.com/BloopAI/vibe-kanban/issues/3039) | 7 | 0 | Per-project "heartbeat" prompt that runs every N minutes (board cleanup, finalize) | Open |

Also notable: #2159 (7👍) for Linear/Trello/Jira integration; #3477 (new, 0👍) asks for optional `external_url`/`external_id` on issues for one-way mirroring; #1220 (7👍, Claude Code `AskUserQuestion` buttons) was closed 2026-11-12 as already fixed in v0.1.19.

**Themes**
1. **Keep the simple personal board** (#2687, #2730, #2509, plus discussion #3424). This is the loudest signal by far, and the project went the other way.
2. **Self-host and own your data after the shutdown** (#3396, #1697 GitLab, #2471 ghcr image).
3. **Integration with external trackers** (GitHub Issues #1677/#479, Linear/Jira #2159, `external_id` #3477).
4. **Autonomy loops** (Ralph mode #1946, heartbeat prompt #3039, dependencies/triggers #1700).
5. **More agents through a standard protocol** (Kiro #1708, ACP #2365, Muse #3483, Antigravity #3492), which is being answered with ACP.
6. **Worktree hygiene** (#765).

## Implications for ticket (delta, 2026-11-14)

- **The market for "a simple local board for my agents" is open.** VK's most-upvoted complaints are about losing the simple personal board, and the board is now gone entirely. Users in #3424 describe VK's lasting value as "which of my N terminals was working on what, and where was I when I come back." `ticket`'s web board + markdown mirror answers that directly; VK refugees are a plausible audience.
- **Survival lesson.** A cloud tier that took the board with it left 28k stars of users with export-only pages. `ticket` should keep stating, as a promise, that there is no hosted dependency and the data is plain files.
- **Steal**: an `external_url`/`external_id` field on tasks for idempotent one-way mirroring (#3477) is cheap and serves the "sync with GitHub/Linear" theme without two-way sync. A per-project scheduled "heartbeat" prompt (#3039) is another idea, but it belongs in an agent runner, not the tracker. A `ticket` task list that agents can query for "ready" work covers most of it.
- **Lower priority now**: VK's MCP orchestration and agent-adapter ideas (ranked 4 and 10 below) are less pressing. VK itself is converging on ACP rather than bespoke adapters, so if `ticket` ever runs agents, it should target ACP.

## Ideas worth stealing for `ticket` (ranked 1–10; each: what + why for a local-first single-binary tracker with embedded web UI; mark [trivial|moderate|hard] effort)

1. **Per-project custom statuses as data, not enum** — `project_status` rows (name/color/sort_order/hidden) instead of a hardcoded status column; `ticket` projects could define their own columns without schema change, and the CLI renders them from the mirror. [moderate]
2. **Fractional-index `sort_order: f64` on tasks** — drag-and-drop ordering inside/across columns by writing one float; no "position of 40 following rows" churn, trivially mirrored to markdown frontmatter. [trivial]
3. **`seen` flag on agent/author turns → unread badges** — `coding_agent_turn.seen` plus a `mark_seen` endpoint: for `ticket`'s human Q&A (`question add`), unread indicators on answers/updates are cheap and delight heavy. [trivial]
4. **MCP server as a thin stdio proxy over the HTTP API** — their `vibe_kanban_mcp` binary is ~small: rmcp router → reqwest to localhost API, with a scoped "orchestrator" router. `ticket serve` could expose the same: `update_task`, `create_task`, `list_tasks`, `get_context` so coding agents close their own tickets, with per-invocation scoping. [moderate]
5. **`simple_id` human issue keys** — UUID PK + per-project `issue_number`/`simple_id` ("PROJ-42") for humans *and* agent tool args; exact-match filter by simple_id already in their `list_issues`. `ticket` IDs could gain stable short keys for MCP/CLI ergonomics. [trivial]
6. **Blocked-by/related relationships as first-class edges** — `issue_relationships` (blocking/related/has_duplicate) rendered on cards and queryable via MCP; a task tracker for agents needs "this blocks that" more than epic hierarchies. [moderate]
7. **Live diff streaming pattern** — notify (debounced FS watcher) → compute diff → JSON Patch over WS (`diff_stream.rs`). If `ticket` ever shows generated patches or workspace state on a task, this is the proven cheap architecture inside one Rust process. [hard]
8. **Queued follow-up messages with draft persistence** — user types while the agent runs; message queues per session and auto-sends on completion, drafts survive restarts (`queued_message.rs` + `DraftFollowUpData` scratch model). Maps to `ticket` task comments sent to a working agent. [moderate]
9. **Grouped notification types + deeplink payloads** — a `notification` table with enum types, `payload.deeplink_path` to the exact panel, grouping kinds (status changes vs comments), seen/dismissed. Cheap to mirror to markdown, powers the web UI bell. [moderate]
10. **Executor adapters behind one enum-dispatch trait + per-agent MCP config merge** — their `CodingAgent` enum with per-agent config-path knowledge (`get_mcp_config`) is the clean way to support many agent CLIs without abstraction sprawl; relevant if `ticket` grows "run agent on this task". Also steal `ts-rs`-style generated-types-with-CI-check as the contract guard for the embedded SPA. [hard]

## Sources (URLs + local cloned file paths you verified)

- https://github.com/BloopAI/vibe-kanban (cloned to `/Users/boyd/wip/ticket/research/vibe-kanban`, depth 1, HEAD `4deb7eca` 2026-04-24, v0.1.44)
- https://api.github.com/repos/BloopAI/vibe-kanban (2026-08-28: stars 27,940, pushed_at 2026-04-24; 2026-11-14: stars 28,688, forks 3,063, open issues+PRs 536, pushed_at 2026-11-12; Apache-2.0)
- Refresh 2026-11-14: `gh api repos/BloopAI/vibe-kanban/commits?since=2026-08-28`; `npm view vibe-kanban time` (0.1.45 on 2026-09-19); PRs https://github.com/BloopAI/vibe-kanban/pull/3387 (board → export-only), /pull/3489 (ACP registry), /pull/3496, /pull/3498, /pull/3503 (telemetry off), /pull/3484 (local CI); issues /issues/3499, /issues/3482, /issues/3477; discussion https://github.com/BloopAI/vibe-kanban/discussions/3424; forks list `gh api repos/BloopAI/vibe-kanban/forks?sort=stargazers` (top active: https://github.com/dexloom/vibe-kanban-indie, 74 stars, last push 2026-08-18)
- https://www.vibekanban.com/blog/shutdown (sunset announcement, April 10 2026)
- https://vibekanban.com/docs/supported-coding-agents (agent list)
- Local: `README.md` (sunsetting banner, install, env vars); `AGENTS.md` (stack map); `Cargo.toml` (workspace crates, axum 0.8/sqlx/git2)
- Data model: `crates/api-types/src/issue.rs`, `project_status.rs`, `workspace.rs`, `notification.rs`; `crates/db/src/models/{workspace,session,coding_agent_turn,execution_process}.rs`; `crates/db/migrations/20251216142123_refactor_task_attempts_to_workspaces_sessions.sql`
- MCP: `crates/mcp/src/task_server/tools/{mod,remote_issues,issue_tags,issue_assignees,issue_relationships,organizations,remote_projects,repos,workspaces,task_attempts,sessions,context}.rs`; `crates/mcp/src/bin/vibe_kanban_mcp.rs`; `docs/integrations/vibe-kanban-mcp-server.mdx`
- Executors/approvals: `crates/executors/src/executors/mod.rs`, `crates/executors/src/approvals.rs`, `crates/executors/src/actions/coding_agent_follow_up.rs`
- Git/PR: `crates/worktree-manager/src/worktree_manager.rs`, `crates/git/src/cli.rs`, `crates/git-host/src/github/cli.rs`, `crates/server/src/routes/workspaces/pr.rs`
- UX: `packages/web-core/src/pages/kanban/KanbanContainer.tsx`, `packages/web-core/src/pages/workspaces/*`, `packages/ui/src/components/{KanbanCardContent,IssueWorkspaceCard,ChatApprovalCard}.tsx`, `crates/services/src/services/{queued_message,diff_stream}.rs`, `crates/server/src/routes/{terminal,preview}.rs`, `docs/workspaces/slash-commands.mdx`
