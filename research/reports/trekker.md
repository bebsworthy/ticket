# Trekker — research report

- **Status line**: https://github.com/obsfx/trekker · MIT · TypeScript on **Bun** (`bun:sqlite`, drizzle-orm, commander; FTS5) · created 2026-01-19, last push 2026-04-10 (v1.11.0; ~4.5 months quiet as of Aug 2026), 75 stars, 1 open issue · install: `bun install -g @obsfx/trekker` (or npm; **requires the Bun runtime**) — VERIFIED (cloned; README, schema, services read). Ambiguity note: "Trekker" returns several unrelated repos; chose obsfx/trekker as the exact match for "lightweight opinionated CLI issue tracker, tasks + epics, local SQLite."

## What it is
A deliberately minimal, opinionated CLI issue tracker "built for AI coding agents." Stores tasks, epics, subtasks, comments, and dependencies in a local SQLite DB (`.trekker/trekker.db`), no server required. Author's stated motivation: he used beads, worried about its codebase growth ("a task tracker is a simple application; it should not need thousands of lines of code"), and built Trekker as the small alternative — "No hook integrations. Just task management." Companion packages (separate repos): `trekker-dashboard` (kanban web UI reading the same SQLite file) and `trekker-claude-code` (Claude Code plugin).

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
- Visual tier is the separate `trekker-dashboard` npm package: kanban board over the same SQLite file, auto-refresh, editable ID prefixes from the UI.

## Agent / AI integration
- **Bun choice is an agent-UX decision**: `bun:sqlite` is "significantly faster than Node.js SQLite drivers, making CLI operations feel instant" — agent-perceived latency is a feature.
- **`--toon` flag on any command**: outputs [TOON format](https://github.com/toon-format/toon), a token-efficient serialization (~fewer tokens than JSON) — src/utils/output.ts swaps the serializer globally (`trekker --toon task list`).
- **Claude Code plugin** (obsfx/trekker-claude-code, separate repo): 26 MCP tools, 13 slash commands, 7 skills, 5 lifecycle hooks, an autonomous task agent; notably **blocks Claude's built-in TaskCreate/TodoWrite to enforce Trekker as the single task store**, and claims multi-instance safety with conflict handling.
- Early Codex plugin (obsfx/trekker-codex, "very early stage").
- `trekker quickstart` is explicitly the pointer agents get ("run `trekker quickstart` if you need to learn how it works") — teach-the-agent-in-band instead of external docs.
- FTS5 full-text search across tasks, epics, subtasks, comments with triggers keeping the index fresh (src/db/client.ts) — pitched as the "search-first workflow to restore context" across sessions.

## Ops & architecture notes
- Smallest footprint of the three surveyed: ~30 TS source files, drizzle migrations via drizzle-kit, commander CLI; requires Bun at runtime (npm install still needs the `bun` binary).
- Storage is opaque SQLite — no markdown mirror, no human-readable files; the DB is the only artifact (README says gitignore it if you don't want it tracked).
- Append-only-style `events` table with snapshots/diffs gives undo/audit for free without event sourcing.
- Dashboard decoupled via shared-file integration: any process (dashboard, plugin, CLI) reads/writes the same `.trekker/trekker.db` — same "file is the truth" posture as plandb/ticket, without any server of its own.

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
