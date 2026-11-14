# Beans — research report

- **Status line** (verified 2026-11-14 via GitHub API): https://github.com/hmans/beans · Apache-2.0 · Go (Cobra, gqlgen GraphQL, Bubbletea TUI) + embedded SvelteKit SPA (`//go:embed`) · created 2025-12-06 · **965 stars (was 908), 77 forks, 39 open issues + 18 open PRs** (GitHub's combined count is 57, vs 56 in Aug) · last commit/push still **2026-04-06**; latest release still **v0.4.2 (2026-03-10)** · health: **stalled**. Seven months without a maintainer commit, the issues keep arriving unanswered, and the repo is not archived · install: `brew install hmans/beans/beans` (now prints a cask deprecation warning on Homebrew 7, #213) or `go install github.com/hmans/beans@latest` — VERIFIED (cloned; README, CLAUDE.md, source read). This is **not** Steve Yegge's `beads` — the repo itself contains a community discussion comparing the two (#29).

## What it is
"An issue tracker for you, your team, and your coding agents." Flat-file tracker: issues ("beans") are Markdown files with YAML front matter in a `.beans/` directory inside the project repo, versioned alongside code. Three interfaces from one Go binary: the `beans` CLI, a Bubbletea TUI (`beans tui`, also built as separate `beans-tui` binary), and a web UI (`beans serve` — embedded SvelteKit SPA over GraphQL with WebSocket subscriptions). Explicitly "agentic-first"; stability warning up front ("under heavy development, schema may change"). Does not accept outside contributions yet.

## Data model & core concepts
- **Bean** (pkg/bean/bean.go): NanoID from filename + optional human slug; front matter = title, status, type, priority, tags, created/updated, **order** (fractional index string); body = Markdown; **parent** (milestone/epic/feature); **blocking**/**blocked_by** lists of bean IDs. Hierarchy and dependencies are plain ID lists in front matter — the file is the database.
- **Fractional indexing** (pkg/bean/fractional.go): base-62 lexicographic order keys; moving a bean rewrites only *that* file, never renumbers neighbors — order survives git merges gracefully.
- **Directory layout as structure**: paths like `epic-auth/abc123-login.md` — parent relationships partly encoded by folders.
- **Project memory**: archived/completed beans stay queryable as history of past work.
- **Config**: `.beans/` dir + `.beans.yml` at repo root, both committed; types, statuses, priorities are user-configurable (config.DefaultTypes etc. feed the agent prompt).
- Roadmap generation: Go text/template renders a `# Roadmap` Markdown doc grouped by Milestone → Epic → beans from the same data.

## Human UX — features & delight (for CLI tools: the TUI/terminal UX counts here)
- **Bubbletea TUI** (internal/tui/): list view with preview pane, detail view, and polished modal pickers for create/status/priority/type/tags/parent/blocking — a real keyboard-first issue triage surface, not an afterthought.
- **Markdown roadmap document** generated from live data (`beans roadmap`, roadmap.tmpl) — the tracker *outputs* the artifact managers actually read.
- Web UI is "the primary development focus": backlog board, per-bean agent chat, git worktree management, file-change diffs, embedded terminal sessions (CLAUDE.md).
- Setup delight: `beans init` then a single line in AGENTS.md — `run beans prime and heed its output`.
- Tag hygiene as a first-class concept: enforced lowercase URL-safe tag grammar with normalize/validate functions.

## Agent / AI integration
- **`beans prime`** (internal/commands/prime.go): renders a Go-template prompt embedding the *actual GraphQL schema* plus configured types/statuses/priorities, so agents get precise, token-targeted instructions generated from the live schema — never stale docs. Hooks for Claude Code SessionStart/PreCompact re-prime automatically; OpenCode plugin does the same.
- **GraphQL query engine** pitched as the agent interface: "allows your agent to get exactly the information it needs, keeping token use to a minimum" (README) — filtered queries instead of dumping flat files into context.
- **Architectural twist** (CLAUDE.md): *all CLI commands internally use GraphQL queries/mutations against the local server* — one code path, one API surface for humans, robots, and the web UI.
- **Per-bean agent chat**: internal/agent spawns real `claude` CLI processes per bean (claude.go: `exec.CommandContext(ctx, "claude", ...)`), parses JSONL streaming output, pub/sub for live updates; agents can even "describe" beans (auto-summarize via Claude) and migrate data-format changes for you when the schema evolves.
- **Worktree-aware agents**: `startWork` creates a git worktree under `~/.beans/worktrees/<project>/`; a worktree agent edits the worktree's own `.beans/` so its status changes travel with the PR (runtime-only until merge — `WithPersist(false)`); `beans-serve` watches and merges "dirty" worktree state until the PR lands.

## Ops & architecture notes
- Closest architectural sibling to `ticket`: single Go binary, embedded SvelteKit SPA via go:embed, WebSocket subscriptions (with `includeInitial: true` full-snapshot-on-connect to avoid load/update races), Playwright e2e for the frontend (frontend/e2e/), Mise-managed tooling, codegen for GraphQL types end to end.
- `beans-serve` is the authoritative runtime state holder: initializes from disk, merges worktree + API changes; file watchers (pkg/beancore/watcher.go, worktree_watcher.go) keep the in-memory index current; search indexing lives in the core engine.
- Ports for worktrees dynamically allocated and persisted in `<id>.meta.json` siblings (internal/portalloc).
- Data format is explicitly unstable; migration story is "ask your agent to migrate the files."
- Frontend also has Playwright + codegen discipline; conventional commits must reference bean IDs (`Refs: bean-xxxx`) — the tracker is used to build itself.

## Ideas worth stealing for `ticket` (ranked 1–6 each; each: what + why for a local-first single-binary tracker with embedded web UI; mark [trivial|moderate|hard] effort)
1. **Schema-generated agent priming (`ticket prime`)** — a command that renders current task types/statuses/priorities plus a compact query schema into one prompt for AGENTS.md. ticket's CLI tree is a frozen golden contract, which makes a *generated* primer the perfect stable-by-construction agent doc; beats hand-maintained instructions that drift. [trivial]
2. **GraphQL-style filtered query for token-minimal agent reads** — a single query surface where agents fetch exactly the fields/filters they need (equivalently: rich `--json --filter` composition). Directly reduces context bloat in agent loops; ticket already has JSON output, this is about composing projections. [moderate]
3. **Fractional-index ordering** — base-62 order keys on tasks so manual board ordering rewrites one record (or one markdown file) instead of renumbering siblings; for ticket's SQLite+mirror split this cuts mirror diffs to a single line per move and avoids merge conflicts. [moderate]
4. **Roadmap-as-template output** — generate a committed Markdown roadmap (milestone → epic → task) from live data, Go text/template style. Complements ticket's per-task markdown mirror with an aggregated human artifact; pure rendering over existing queries. [trivial]
5. **Status changes ride with the branch (worktree mode)** — beans' insight that an agent's status flip shouldn't touch main until its PR merges maps to ticket's sync/mirror story: scoped, branch-local task state that merges with the code. Big conceptual lift but a differentiating multi-agent feature. [hard]
6. **Archive-as-project-memory** — completed tasks remain first-class queryable ("what did we do about X last month?") rather than invisible; pairs naturally with ticket's FTS index as a distinct "memory" search scope. [trivial]

## Changes since Aug 2026 (refreshed 2026-11-14)

- **No commits, releases or merged PRs since 2026-04-06.** The last default-branch commits are `fix: be more explicit about including modified beans in commits` (04-06) and the chat-composer features #172/#173 (03-21). Unmerged feature branches remain: `feat/custom-properties` (2026-03-07, custom front-matter properties) and `feat/mcp` (stub, 2025-12-13). **Unverified:** whether either will ship.
- **Since Aug, only one new issue and two drive-by PRs**: [#213](https://github.com/hmans/beans/issues/213) (Homebrew cask uses the deprecated `postflight`; a commenter traced it to `.goreleaser.yaml`), and [#215](https://github.com/hmans/beans/pull/215)/[#216](https://github.com/hmans/beans/pull/216) from one fork owner. The project still states that it doesn't accept outside contributions.
- **Scaling/data-integrity bugs filed just before the window and still unanswered**:
  - [#210](https://github.com/hmans/beans/issues/210): `beans list -S` rebuilds the whole in-memory Bleve index on every call, which took 7m35s and 600 MB RSS at about 8k beans; `archive/` is still indexed.
  - [#211](https://github.com/hmans/beans/issues/211): `create` doesn't reject duplicate IDs, and collisions are "near-certain" at `id_length` 4.
  - [#208](https://github.com/hmans/beans/issues/208): `update` drops unknown front-matter keys.
  - [#205](https://github.com/hmans/beans/issues/205): `--if-match` etag skew and lost updates under concurrent writes.
- **Web:** no new posts found. A third-party aggregator (https://www.sourcepulse.org/projects/22593152) also lists the last commit as 2026-04-06.
- **Numbers:** stars 908→965 (still growing organically while dormant), open issues+PRs 56→57.

## Most-requested features (GitHub issues)

22 issues have any reactions. Top by 👍:

| # | 👍 | Ask | Status |
|---|---|---|---|
| [#41](https://github.com/hmans/beans/issues/41) | 9 | TUI: hide closed/scrapped beans, better filtering | open |
| [#213](https://github.com/hmans/beans/issues/213) | 4 | Fix the Homebrew cask deprecation warning (packaging bug) | open |
| [#79](https://github.com/hmans/beans/issues/79) | 2 (4 comments) | TUI should use ANSI colours so it follows the terminal theme | open |
| [#73](https://github.com/hmans/beans/issues/73) | 2 | Archived beans are indistinguishable in the TUI and `list` | open |
| [#70](https://github.com/hmans/beans/issues/70) | 2 | Help text is unreadable (white) in light theme | open |
| [#65](https://github.com/hmans/beans/issues/65) | 1 (7 comments) | Enhancements to `beans prime`: tell agents not to start work on create, escape backticks, etc. | open |

Runners-up at 1 👍: [#62](https://github.com/hmans/beans/issues/62) (Claude keeps misusing the `--blocking` flag), [#177](https://github.com/hmans/beans/issues/177) (collapsible sidebar), and [#179](https://github.com/hmans/beans/issues/179) (multiple agent questions are presented all at once). The themes are **filtering out done/archived work**, **theme-aware terminal UI**, and **agent-proofing the CLI and primer**.

## Implications for ticket (Nov 2026 delta)

- Beans is the closest *product* sibling (single binary + embedded SPA + agent priming), and it has stalled while still collecting stars. Users are left with open scale and integrity bugs, which is an opening for ticket to be the maintained version of that idea.
- Its open bugs are ticket's checklist, and ticket's SQLite + FTS design already answers most of them:
  - #210: a persistent index, not one rebuilt per call; exclude or scope archived items.
  - #211: collision-checked IDs. This is relevant to ticket's new hash IDs (TCK-xxxx): make sure creation rejects collisions.
  - #208: round-trip unknown front-matter keys in the markdown mirror.
  - #205: real optimistic concurrency.
- Top UX asks are cheap for ticket: default-hide done/archived in lists and TUI-like views (#41, #73); light/dark-safe CLI colours (#70, #79); and agent-misuse feedback folded into the primer and help (#62, #65). On #179, ticket's questions loop should present agent questions one at a time or as a clear queue.

## Sources (URLs + local cloned file paths you verified)
- https://github.com/hmans/beans (GitHub API: 908 stars, Apache-2.0, Go, pushed 2026-04-06; releases v0.4.2 2026-03-10)
- /Users/boyd/wip/ticket/research/beans/README.md
- /Users/boyd/wip/ticket/research/beans/CLAUDE.md (architecture, worktree state model, agent sessions)
- /Users/boyd/wip/ticket/research/beans/pkg/bean/bean.go (Bean struct, tag grammar)
- /Users/boyd/wip/ticket/research/beans/pkg/bean/fractional.go (fractional indexing)
- /Users/boyd/wip/ticket/research/beans/internal/commands/prime.go, roadmap.tmpl (prompt + roadmap generation)
- /Users/boyd/wip/ticket/research/beans/internal/tui/ (Bubbletea), internal/agent/claude.go (Claude spawning), gqlgen.yml, frontend/ (SvelteKit + Playwright)
- https://github.com/hmans/beans/discussions/29 (beans vs beads comparison thread)
- https://news.ycombinator.com/item?id=46487580 (HN: "I replaced Beads with a faster, simpler Markdown-based task tracker")
- Refresh 2026-11-14: GitHub API (`repos/hmans/beans`, commits, branches, releases, search/issues sorted by reactions, issues #205/#208/#210/#211/#213, PRs #215/#216); fresh shallow clone at /Users/boyd/wip/ticket/research/beans; https://www.sourcepulse.org/projects/22593152 (secondary)
