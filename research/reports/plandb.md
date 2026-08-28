# PlanDB — research report

- **Status line**: https://github.com/Agent-Field/plandb · Apache-2.0 · Rust (clap, rusqlite/bundled SQLite, axum, tokio, ULID) · created 2026-03-04, last push 2026-05-05 (v0.2.1; ~3.5 months quiet as of Aug 2026), 101 stars · install: `curl -fsSL https://agentfield.ai/plandb/install | bash` or `cargo install --path .` — VERIFIED (cloned, README + docs/ARCHITECTURE.md read)

## What it is
A local-first, single-binary, SQLite-backed "coordination primitive" for AI coding agents — pitched as "Linear/Jira for your agents." The `.plandb.db` file *is* the entire coordination layer: task graph, dependency engine, work queue, handoff protocol, audit log. No daemon, no config, no network. Part of the AgentField ecosystem (task-planning layer for agentfield; SWE-AF uses it internally). Its stated bet: "most agent workloads don't need a service. They need a file."

## Data model & core concepts
- **Compound graph** — two orthogonal structures: a *place graph* (containment: tasks contain subtasks recursively, like folders/filesystem) and a *link graph* (dependencies: DAG edges between any tasks at any depth, freely crossing containment boundaries, like a Makefile). ARCHITECTURE.md argues a hierarchical DAG that forces deps to follow the tree can't model "frontend component depends on backend API."
- **Task state machine**: `pending → ready → claimed → running → done/failed`, with `pause` back to ready, `retry`, and "lenient done" (auto-transitions from ready/claimed/running — added after observing agents wasting "83% of session time fighting the state machine").
- **Dependency kinds**: `feeds_into` (result data flows downstream), `blocks` (ordering only), `suggests` (soft, non-blocking).
- **Readiness as SQL VIEW**: `task_readiness` VIEW computes unmet deps; `promote_ready_tasks()` bulk-promotes in one UPDATE. "The graph structure *is* the scheduling algorithm." Deliberately no triggers (batch efficiency, predictable timing, no trigger storms).
- **Handoff protocol**: `plandb done t-x --result '{...}'` stores untyped JSON on the task; when another agent claims a downstream `feeds_into` task via `go`, upstream results are auto-included in the payload — agents receive predecessor output "without knowing Agent A exists."
- Other tables: projects, artifacts, events, task_tags, task_notes, task_files, `learnings` (+ FTS5 virtual table, learning_tags), plandb_meta.
- **IDs**: 5-char (`t-k3m9`, prefix + 4 random alnum, ~1.6M space), custom via `--as`, Levenshtein typo suggestions.

## Human UX — features & delight (for CLI tools: the TUI/terminal UX counts here)
- `plandb watch` — live-updating terminal dashboard that refreshes every N seconds (src/cli/mod.rs).
- `plandb status --detail` as "sprint board"; `plandb use t-backend` to zoom into a subtree (with `use ..` to go back) so lists and claims are scoped — subtree ownership per agent.
- `plandb critical-path` (longest dependency chain) and `plandb bottlenecks` (what blocks the most downstream work) — retrospective/triage views.
- `plandb export`/`import` YAML decomposition patterns for reuse across projects; `decompose`/`replan` accept YAML specs for bulk subtask creation.
- `plandb what-if cancel t-abc` — snapshot-and-simulate preview of destructive mutations (what gets cancelled, what gets stranded) before committing.
- Zero-config philosophy: installer writes nothing to project dirs; DB is a single file you can `cp`/`sqlite3`.

## Agent / AI integration
This is the product's entire center of gravity:
- **Three interfaces, one truth**: CLI (shell agents), MCP server (`plandb mcp`, stdio JSON-RPC — src/mcp/), HTTP API (`plandb serve`, axum REST + SSE for dashboards). All read the same SQLite file.
- **Self-installing agent config**: install.sh detects and configures Claude Code (rules file + `/plandb` skill with a 6-phase workflow), Cursor, Codex (`AGENTS.override.md`), Gemini CLI (`GEMINI.md`), OpenCode, Windsurf, Aider; `plandb prompt --for cli|mcp|http` emits tailored instructions.
- **`plandb go` / `plandb done --next`** as the minimal agent loop: atomic claim (single `UPDATE ... WHERE status='ready' ... RETURNING` — SQLite statement-level serialization *is* the lock manager) plus auto-advance to the next unblocked task.
- **Porcelain/plumbing split** (git-inspired) plus **hidden aliases** born from watching a Gemini Flash agent flail through `list/ls/tasks/plan/track...` before finding the real command — plandb now accepts all of them, with `infer_subcommands` for any prefix. Agents "don't read documentation; they read --help."
- **Heartbeat + sweeper**: agents prove liveness; stale tasks auto-requeue (retries) or fail; composites roll up child status.
- **Context store / learnings**: `plandb context --kind discovery` records findings, auto-linked to the running task; FTS5/BM25 search auto-surfaces related context when a *different* agent later claims a related task — "knowledge finds you" without anyone searching.
- **Pre/post conditions**: `--pre`/`--post` strings agents see at claim/complete time.
- **Plan-adaptation primitives**: insert, amend, pivot (replace a subtree), split, decompose, replan — mapped 1:1 to "the six things that go wrong mid-flight."

## Ops & architecture notes
- SQLite in WAL mode; design target 1–50 agents (statement-serialized writes fine at that scale; Postgres comparison table justifies embedded choice). Copy-the-file portability is a first-class feature.
- Events are *side-effects for observability* (SSE streams), explicitly not event sourcing — state is always directly queryable.
- Composites auto-complete recursively (bounded 64 levels) when all children finish, cascading unlock upstream.
- Rust crate: rusqlite (bundled), axum 0.7, clap 4, ULID, serde_yaml; version 0.1.0 in-tree but releases at v0.2.1.
- Performance table in docs: claim <1ms, complete+promote <5ms, readiness VIEW the most expensive op (<50ms under 5k tasks).

## Ideas worth stealing for `ticket` (ranked 1–6 each; each: what + why for a local-first single-binary tracker with embedded web UI; mark [trivial|moderate|hard] effort)
1. **`what-if` preview for destructive mutations** — snapshot-and-simulate diff (what cancels, what strands) returned before applying. Cheap to build on ticket's existing store (clone state in a transaction, roll back), huge safety win for both humans and agents driving the CLI/web. [moderate]
2. **Agent-vocabulary aliases + `infer_subcommands`** — accept `ls/finish/complete/overview` etc. as hidden aliases because agents guess commands from `--help`. Directly reduces agent flailing against ticket's frozen CLI tree *without changing the tree* (hidden aliases don't move goldens). [trivial]
3. **Readiness as a SQL VIEW + bulk promote** — dependency unblocking computed in one VIEW and applied in one UPDATE after completion, rather than per-write trigger logic; mirrors ticket's FTS-in-SQL philosophy (all state transitions live in `store/`, inspectable via sqlite3). [moderate]
4. **Auto-surfacing BM25 context on claim** — when an agent/human picks up a task, auto-attach excerpts from notes on *related* tasks (title/dependency proximity) so knowledge compounds across sessions. ticket already has FTS + notes; this is a ranking + payload tweak in `go`-equivalent flows. [moderate]
5. **Heartbeat + stale-claim sweeper** — timestamps on in-progress claims plus a background requeue after timeout, making multi-agent (or multi-terminal) use safe without a server. Small schema addition (append-only migration) + sweeper loop. [moderate]
6. **Critical-path / bottleneck reports** — two pure-graph read-only commands (`critical-path`, `bottlenecks`) over the dependency table; cheap, high-signal planning views for the CLI *and* the embedded web UI. [moderate]

## Sources (URLs + local cloned file paths you verified)
- https://github.com/Agent-Field/plandb (repo metadata via GitHub API: 101 stars, Apache-2.0, Rust, pushed 2026-05-05)
- /Users/boyd/wip/ticket/research/plandb/README.md
- /Users/boyd/wip/ticket/research/plandb/docs/ARCHITECTURE.md
- /Users/boyd/wip/ticket/research/plandb/src/db/schema.rs (tables, learnings FTS5, task_readiness VIEW)
- /Users/boyd/wip/ticket/research/plandb/src/cli/mod.rs (watch, command surface)
- /Users/boyd/wip/ticket/research/plandb/install.sh (agent framework auto-config)
- /Users/boyd/wip/ticket/research/plandb/Cargo.toml
- GitHub releases API (v0.2.1, 2026-05-05)
- Secondary (not verified in depth): https://hysenlabs.com/en/projects/agent-field-plandb
