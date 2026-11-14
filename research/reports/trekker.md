# Trekker — research report

- **Status line**: https://github.com/obsfx/trekker · MIT · TypeScript on **Bun** (`bun:sqlite`, drizzle-orm, commander; FTS5) · created 2026-01-19, **last push 2026-10-30 (v1.12.1)**, **88 stars, 7 forks, 1 open issue (verified 2026-11-14 via GitHub API + npm)** (Aug 2026: v1.11.0, ~4.5 months quiet, 75 stars, 1 open issue). The quiet spell ended with a burst of 4 releases from 2026-10-24 to 2026-10-30 that put a web UI inside the CLI (`trekker serve`) · install: `bun install -g @obsfx/trekker` (or npm; **requires the Bun runtime**) — VERIFIED (cloned; README, schema, services read). Ambiguity note: "Trekker" returns several unrelated repos; chose obsfx/trekker as the exact match for "lightweight opinionated CLI issue tracker, tasks + epics, local SQLite."

## What it is
A deliberately minimal, opinionated CLI issue tracker "built for AI coding agents." Stores tasks, epics, subtasks, comments, and dependencies in a local SQLite DB (`.trekker/trekker.db`), no server required. Author's stated motivation: he used beads, worried about its codebase growth ("a task tracker is a simple application; it should not need thousands of lines of code"), and built Trekker as the small alternative — "No hook integrations. Just task management." ~~Companion packages (separate repos): `trekker-dashboard` and `trekker-claude-code`.~~ *(Stale as of 1.12.0: the dashboard is now `trekker serve`, built into the CLI. The Claude Code and Codex plugins moved into `plugins/` in the main repo. All three companion repos were archived on 2026-10-24.)* The README now opens with "A small CLI issue tracker for AI coding agents" and a screenshot of the board, so the web UI is now the main thing it shows off.

## Data model & core concepts
- Drizzle schema (src/db/schema.ts): `projects`, `project_config`, `epics`, `tasks` (self-referencing `parentTaskId` for subtasks, optional `epicId`, tags as text), `comments`, `dependencies` (taskId → dependsOnId), `id_counters` (per-prefix sequential IDs), `events` (audit log: action, entityType, entityId, full JSON **snapshot** for create/delete, JSON **diff** for update).
- Three entity families with configurable ID prefixes: `EPIC-n`, `TREK-n` (tasks + subtasks), `CMT-n` (comments). Prefixes uppercase, unique per family, never rewritten retroactively — only new IDs change.
- Statuses: tasks `todo | in_progress | completed | wont_fix | archived`; epics `todo | in_progress | completed | archived`. Priority 0–5 (Critical → Someday), default Medium(2).
- Ready rule: top-level task, status `todo`, all deps resolved (`completed`/`wont_fix`/`archived`).
- Per-project DB in `.trekker/` (gitignore-able — no claim to be the source of truth in git); `trekker init --issue-prefix FEAT --epic-prefix PLAN --comment-prefix NOTE`.

## Human UX — features & delight (for CLI tools: the TUI/terminal UX counts here)
- No built-in TUI; terminal UX is classic CLI with disciplined ergonomics: every list command paginates (`--limit`/`--page`, default 50, newest first) and `trekker list` unifies epics/tasks/subtasks with `--type/--status/--priority/--sort title:asc,created:desc`.
- **`trekker ready`** is the signature view: each unblocked task followed by indented "-> unblocks TREK-2 | todo | P1 | Build API layer" lines — a forward-looking queue, not just a filtered list.
- `trekker history` audit log with `--entity/--type/--action/--since/--until` filters.
- `trekker quickstart` dumps the full usage guide in-terminal — doubles as the agent onboarding doc.
- Visual tier: **`trekker serve`** (since 1.12.0) serves a local board on 127.0.0.1:3000 (or the next free port; `--open` opens a browser). It has drag-and-drop across and within columns, list/history pages with filters, inline-editable task/epic pages, and live updates when an agent writes through the CLI. It replaces the old separate `trekker-dashboard` npm package.

## Agent / AI integration
- **Bun choice is an agent-UX decision**: `bun:sqlite` is "significantly faster than Node.js SQLite drivers, making CLI operations feel instant" — agent-perceived latency is a feature.
- **`--toon` flag on any command**: outputs [TOON format](https://github.com/toon-format/toon), a token-efficient serialization (~fewer tokens than JSON) — src/utils/output.ts swaps the serializer globally (`trekker --toon task list`).
- **Claude Code plugin** (now `plugins/claude-code`, plugin v2.0+): **no MCP server any more**. The `trekker_*` MCP tools were dropped on 2026-10-24 (commits d5bccb7, 91201a7), and skills, commands, hooks and the agent run the `trekker` CLI through Bash with `--toon`. It ships 13 slash commands (`/trekker:prime|create|list|show|ready|start|done|blocked|epic|...`), 7 skills (incl. `find-duplicates`, `smart-query`, `task-sync`), a `task-agent`, and 3 hooks: SessionStart, PreCompact, and **TaskCompleted**. The TaskCompleted hook exits 2, keeping Claude's own task open, while a Trekker ID named in the task is still in progress, so the agent has to add a summary comment and complete the Trekker task first. *Correction:* the August claim that it "blocks TaskCreate/TodoWrite" was already stale. That PreToolUse hook (`block-internal-tasks.sh`) was removed 2026-04-10 (ff7dce7). Now the SessionStart text tells Claude not to use them, and the `task-sync` skill mirrors Trekker into TodoWrite.
- **Codex plugin** (now `plugins/codex`, same marketplace: `codex plugin marketplace add obsfx/trekker`), using the portable `plugin.json` (agent-plugins 1.0.0 schema). The release script bumps the CLI and both plugins to the same version.
- `trekker quickstart` is explicitly the pointer agents get ("run `trekker quickstart` if you need to learn how it works") — teach-the-agent-in-band instead of external docs.
- FTS5 full-text search across tasks, epics, subtasks, comments with triggers keeping the index fresh (src/db/client.ts) — pitched as the "search-first workflow to restore context" across sessions.

## Ops & architecture notes
- Smallest footprint of the three surveyed in Aug (~30 TS source files then; **Nov 2026: 64 `.ts` files in `src/` plus 414 `.ts/.tsx` files in `ui/`**, so the "tiny tracker" pitch now covers only the CLI core), drizzle migrations via drizzle-kit, commander CLI; requires Bun at runtime (npm install still needs the `bun` binary).
- Storage is opaque SQLite — no markdown mirror, no human-readable files; the DB is the only artifact (README says gitignore it if you don't want it tracked).
- Append-only-style `events` table with snapshots/diffs gives undo/audit for free without event sourcing.
- ~~Dashboard decoupled via shared-file integration, without any server of its own.~~ *(Stale.)* Since 1.12.0 `trekker serve` is a Bun.serve REST + SSE server (`src/server/`) bound to 127.0.0.1. It serves the React 19 UI as **one gzipped HTML file embedded in the CLI**, with paged item/history/search endpoints and ranked board moves. Live updates work by polling the `events` table (plus SQLite `data_version`) every 100 ms (`src/server/event-feed.ts`) and pushing over SSE, so CLI writes from agents show up without any IPC. Board columns and lists are virtualized and load 50 rows at a time, which the README says stays fast on 10k-ticket projects.
- Concurrency: `PRAGMA busy_timeout` (src/db/client.ts) means concurrent agent writes wait instead of failing. 1.11.2 added indexes on dependency columns and stopped locking on every open.

## Changes since Aug 2026 (refreshed 2026-11-14)

The project was quiet from 2026-04-10 until **2026-10-24**, then shipped four releases in a week (npm publish times; there are no GitHub Releases, only tags `v1.11.1`–`v1.12.1`):

- **1.11.1 (2026-10-24)**: README rewritten to lead with "why". Both agent plugins moved into this repo (`plugins/claude-code`, `plugins/codex`, history imported), and the MCP server was **dropped** in favor of CLI-first plugins (breaking change for plugin users; plugin v2.0). Search now skips empty snippets on title-only matches.
- **1.11.2 (2026-10-24)**: invalid FTS5 queries fall back to plain text (7c66357). Dependency columns are indexed and the DB no longer takes a lock on every open (c140234). Hook output is trimmed on large projects. The TaskCompleted gate was fixed (e785c97): the old auto-complete hook could have closed an *unrelated* task on a 10k-task project by keyword match.
- **1.12.0 (2026-10-24)**: **`trekker serve`**, a web UI built into the CLI (86c0359). REST + SSE on 127.0.0.1, React 19 + Tailwind, virtualized board and list views, drag-to-reorder and status moves, history page, inline editing. Storybook stories exist for every component. The UI ships as one gzipped HTML file inside the CLI. `@obsfx/trekker-dashboard` is retired.
- **1.12.1 (2026-10-30)**: UI polish (type dropdown in the create dialog, tag summarization with tooltip). The live-connection indicator was removed.
- **Repos archived 2026-10-24**: [trekker-dashboard](https://github.com/obsfx/trekker-dashboard) (11★), [trekker-claude-code](https://github.com/obsfx/trekker-claude-code) (4★), [trekker-codex](https://github.com/obsfx/trekker-codex) (0★).
- **Health**: one maintainer (obsfx). 88★ (+13 since Aug), 7 forks, still Bun-only at runtime. Small but alive: the October burst was a deliberate consolidation, not maintenance churn.
- **Unchanged**: still no git-merge or branch story for `.trekker/trekker.db` (#3 open; the maintainer said in March he needs it too, but nothing has shipped). Still no markdown or human-readable mirror. Semantic search (PR #1) and multi-DB (PR #2) were never merged.

### Implications for ticket (delta)

- **Trekker now competes on `ticket`'s signature feature.** It has a single-binary-ish CLI with an embedded local web UI over the same per-project SQLite, live updates as agents write, and drag-and-drop. The differentiators left for `ticket` are the **git-friendly markdown mirror** (Trekker's DB is opaque and merge-hostile, which is exactly its one open issue), the **agent↔human questions loop**, a true single static binary (Trekker needs Bun installed), and semantic search.
- **Polling the events table plus SQLite `data_version` and pushing over SSE** is a cheap, proven way to get "live updates when the CLI writes" with no IPC. Worth comparing with how `ticket serve` picks up out-of-process CLI writes. [trivial–moderate]
- **Dropping MCP for CLI-first plugins** is a second data point (alongside Task Master's tool-count control) that agents do fine driving a well-documented CLI with a compact output mode. That backs `ticket`'s CLI-plus-markdown contract over building out MCP.
- **Completion gating through Claude Code's `TaskCompleted` hook** (exit 2 until the tracker task has a summary and is closed) is a neat pattern for a `ticket` Claude Code plugin. It enforces "leave a note before closing" without the tracker writing anything. [trivial]
- **10k-ticket scale as a design target** (virtualized columns, 50-row pages, dependency indexes) is a useful benchmark for `ticket`'s perf budgets.

## Most-requested features (GitHub issues)

**Very few issues: 5 issues/PRs total ever, all with 0 👍.** Ranking by reactions means nothing at this size, so here is all of it (verified 2026-11-14):

| Item | 👍 | Comments | Ask | Status |
|---|---|---|---|---|
| [#3](https://github.com/obsfx/trekker/issues/3) | 0 | 1 | Does trekker handle merging from multiple branches/worktrees? | **Open**. Maintainer (2026-03-30): not supported, "I'll add that thing in close future" |
| [#4](https://github.com/obsfx/trekker/issues/4) | 0 | 3 | Option to change `issue_prefix` | Closed; shipped in 1.11.0 via PR [#5](https://github.com/obsfx/trekker/pull/5) |
| [#2](https://github.com/obsfx/trekker/pull/2) (PR) | 0 | 5 | Multiple DBs (one per team member, committable) + drop `unixepoch` dependency | Closed unmerged |
| [#1](https://github.com/obsfx/trekker/pull/1) (PR) | 0 | 1 | Semantic search with an embedded AI model | Closed unmerged |

Discussions are not enabled. **Themes:** (1) **team/git collaboration**: branches, worktrees, per-person DBs (#3, #2). This is the only recurring theme, and `ticket`'s markdown mirror and merge rules answer it directly. (2) ID customization (#4, done). (3) semantic search (#1, rejected, which fits the author's minimalism).

## Ideas worth stealing for `ticket` (ranked 1–6 each; each: what + why for a local-first single-binary tracker with embedded web UI; mark [trivial|moderate|hard] effort)
1. **Token-efficient output mode** — a `--toon`-style flag (or compact table/JSONL profile) that trades human formatting for tokens on every command. Agents are ticket's biggest API consumers; a documented "agent output profile" is cheap and compounding. [trivial]
2. **`ready` with forward unblocks** — the ready listing that also shows *what each task unblocks* (downstream dependents with status/priority). One recursive query over ticket's dependency table; turns "what can I do" into "what should I do next and why it matters." [trivial]
3. **In-band agent onboarding command** — `trekker quickstart` prints the full usage guide so a cold agent self-trains without external docs. ticket's frozen help text is already golden: a `ticket quickstart` that composes help + conventions + example flows into one agent-readable page stays in sync for free. [trivial]
4. **History with JSON snapshots + diffs per event** — trekker's events table stores full snapshot on create/delete and field diff on update, enabling precise `history --entity` replay/undo. Upgrades ticket's audit story for both the web UI (timeline rendering) and agents (state diffing). [moderate]
5. **Configurable ID prefixes per project** — `--issue-prefix FEAT` so generated IDs match the host project's naming scheme (never rewriting old IDs). Cheap, and makes ticket's IDs feel native in any repo rather than imposing one scheme. [moderate]
6. **Search-as-context-restore** — pitch FTS explicitly as "search-first workflow to restore session context": a documented agent pattern where a new session searches before creating duplicates. ticket has the FTS index; this is UX/docs + maybe a `--since`/`--type` search polish. [trivial]

## Sources (URLs + local cloned file paths you verified)
- https://github.com/obsfx/trekker (GitHub API: 75 stars, MIT, TypeScript, pushed 2026-04-10; tag 1.11.0)
- /Users/boyd/wip/ticket/research/trekker/README.md
- /Users/boyd/wip/ticket/research/trekker/src/db/schema.ts (full Drizzle schema incl. events snapshot/diff)
- /Users/boyd/wip/ticket/research/trekker/src/db/client.ts (FTS5 index + triggers)
- /Users/boyd/wip/ticket/research/trekker/src/services/ready.ts, src/utils/output.ts (TOON mode)
- /Users/boyd/wip/ticket/research/trekker/package.json
- https://github.com/obsfx/trekker-dashboard (companion kanban; README-referenced)
- https://github.com/obsfx/trekker-claude-code (Claude Code plugin; README-referenced)
- https://github.com/toon-format/toon (TOON serialization format)
- Nov 2026 refresh (clone re-made at `/Users/boyd/wip/ticket/research/trekker`, HEAD f38c6b8 2026-10-30): `git log --since=2026-04-01`; commits 86c0359 (serve), d5bccb7 + 91201a7 (MCP dropped), e785c97 (TaskCompleted gate), c140234 (indexes/locking), ff7dce7 (PreToolUse block removed); `src/server/{app,constants,event-feed}.ts`, `src/commands/serve.ts`, `plugins/claude-code/{README.md,hooks/hooks.json}`; `gh api repos/obsfx/trekker` + `/issues?state=all`; `npm view @obsfx/trekker time`; companion repos' `archived` flags via `gh api`.
