# kata — research report

- **Status line**: https://github.com/kenn-io/kata (formerly `wesm/kata`; the GitHub API redirects `repos/wesm/kata` → `kenn-io/kata`) · MIT · Go (single binary: CLI + daemon + Bubbletea-style TUI + daemon-served web UI from `packages/kata-ui`) · created 2026-04-30, last push 2026-11-14, **520 stars**, 53 forks, 125 open issues+PRs · 29 GitHub releases from v0.5.0 (2026-06-23) to **v0.23.0 (2026-11-09)** · ~1,100 commits; the last 100 come from 7+ human authors, including Wes McKinney · install: `brew install kata`, curl installer, `.deb`/`.rpm`, `go install go.kenn.io/kata/cmd/kata@latest` (no web UI on that path) · docs: https://katatracker.com/docs/ — VERIFIED (shallow clone: README, docs/guide, docs/workflows, docs/reference/mcp.md, changelog; GitHub API for numbers, 2026-11-14).

## What it is
"The issue tracker built for coding agents and the humans steering them." It is a local task **ledger** that agents drive from the CLI (create → claim → comment → close with evidence). Humans supervise the same data in `kata tui` or `kata ui`. kata deliberately rejects beads' in-repo model: state lives in SQLite under `KATA_HOME`, managed by a local daemon, and the repo commits only a small `.kata.toml` pointer ("the ledger is a local service next to your workspaces, not data carried in the repository"). For sharing you opt into a remote daemon, federation (hub/spoke with signing keys) or Postgres (`KATA_DSN`). It ships `kata import --source-format beads` and a "Migrating from Beads" guide, so it is aimed at beads users who are leaving.

## Data model & core concepts
- **Project** is the namespace. A **workspace** (a directory) binds to a project through `.kata.toml`. Many clones and worktrees can share one project.
- **Issue identity**: a ULID `uid` plus a visible `short_id` taken from the ULID suffix and extended on collision (`abc4`, `kata#abc4`). Legacy numeric refs were removed. This is the same idea as ticket's hash ids.
- **Issue state**: title, body, open/closed, **close reason + close evidence**, labels, owner, priority 0–4, comments, relationships, event history. Issues are soft-deleted and can be restored; a purge keeps tombstones so external refs still resolve.
- **Relationships**: `parent` (one), `blocks`/`blocked_by`, `related`. Links can span projects. `kata ready` = open issues with no open predecessors. **Schedules** and **`someday`** keep an issue out of the queue; a deadline does not.
- **Actor** on every mutation: `--as > $KATA_AUTHOR > $USER > git user.name`. In identity mode, server-issued tokens decide the actor and request-body actor strings are ignored.
- **Comments as evidence**: comments have handles (`c:xbzxrq`). Replies can be typed `--confirm` / `--refute` / `--supersede`, each with its own evidence note. Conflicting assertions stay visible side by side, with no automatic resolution.
- **Durable events** (schema at v51), **leases**, **recurrence** and **cron jobs/workflows** with per-run evidence.

## Human UX — features & delight
- **TUI** (`kata tui [ref]`) and **web UI** (`kata ui [ref]`) over the same daemon. The web UI opens on an **Inbox**. Deep links use UIDs, so bookmarks survive renames. `show`/`list`/`ready`/`search` output and MCP summaries carry a `web_url`.
- **Attention / inbox**: `kata notify <ref> --to <actor>` flags an issue for a person or agent with a reason, and `--clear` resolves the flag. `kata inbox` and the TUI can be pointed at a sub-agent's own inbox (`KATA_INBOX_USER`).
- Relation counts on comments open a chronological evidence picker, with keyboard navigation in the TUI and accessible controls on the web.
- **Sync connectors** to GitHub, Linear, Plane, Notion, Todoist, TickTick, Twenty and Forgejo (docs/operations/*). The tool is local-first, but it reaches out to these trackers.
- Settings can turn on "search by meaning" (semantic search) and restart the daemon from the UI.

## Agent / AI integration
- **Operating contract**: `kata quickstart` (alias `agent-instructions`) prints it. In short: search before creating, pass `--idempotency-key` on create, prefer `--agent` output, `claim` before working, and close only when verified, using `--done --message --test <cmd> | --commit <sha>`. A five-step loop in the README spells it out.
- **Contract injection**: `kata init --with-agents` writes a managed block into AGENTS.md/CLAUDE.md. `kata agent setup` (on `main`, not yet released as of v0.23.0) installs SessionStart hooks for Claude Code and Codex. `kata agent-contract-hook` emits Codex's structured JSON. The static block and the hook-injected text are rendered from one canonical body, "so static and session-injected guidance cannot drift".
- **`--agent` output mode**: line-oriented `OK ready count=1` / `- issue=bvpb title="…" labels=stage`, which is terse and greppable. `--json` is also available.
- **Idempotent creates**: creation keys are kept for 7 days, so a retry after a lost response does not duplicate the issue.
- **MCP** (`kata mcp serve`, stdio or Streamable HTTP) uses a **progressive tool catalog**. Loader tools (`kata.load_issue_discovery`, `kata.load_issue_mutation`, `kata.load_coordination`, `kata.load_leases`, `kata.load_cron`, … 18+ sections) enable groups of tools on demand instead of listing ~100 tools up front. `kata.skills` serves agent guides over MCP.
- **Sub-agent identity**: `KATA_TEAMMATE` attributes a helper's writes. `kata comment --reply` and coordinator broadcasts support multi-agent review threads.
- **Gated workflows** (docs/workflows/gated-workflows.md) are a convention, not an enforced gate: a parent issue per run, child stages chained with `--blocked-by`, a human-owned approval stage, and workers that pick from `kata ready --unowned --label stage`.
- **Semantic search** is opt-in. It uses an OpenAI-compatible `/embeddings` endpoint (Ollama or hosted) or a shared local embeddings server, chunks long issues instead of truncating them, and fuses lexical FTS with vector results by **reciprocal rank fusion**. The stated goal is catching duplicates before an agent creates them.

## Ops & architecture notes
- Daemon architecture with `kata daemon status` (exit-code contract: 0 ready, 7 version mismatch, 3 unknown daemon). The HTTP service can be embedded in other Go programs (`Service.HandlerAt`) and served under a URL subpath.
- Backends: SQLite (default) or Postgres, with migration docs per schema version. Includes backup/restore and storage inspection.
- Federation: hub/spoke with signing keys, enrollment revocation, quarantine and adoption pushes merged by `updated_at`. This is team-scale machinery that a solo user mostly never needs.
- **Pre-1.0**: the README says command contracts and UI details may still change.

## Standout ideas
1. **Close-as-claim with evidence**: closing is an explicit completion claim carrying a reason, message, test command and/or commit, plus the actor. `kata.audit_closes` exists to review those claims afterwards.
2. **Typed replies on findings** (`--confirm`/`--refute`/`--supersede`), with conflicts kept visible rather than resolved.
3. **Progressive MCP tool catalog**: loader tools keep the session-start token cost small while still exposing a large surface.
4. **One canonical contract body** rendered into AGENTS.md, into SessionStart hooks and into `quickstart` output, so the three can't drift.
5. **Idempotency keys on create**, a cheap fix for duplicate issues created on agent retries.
6. **Attention signals** (`notify --to`), separate from assignment.

## Weaknesses
- Scope has grown quickly: cron, workflows, federation, teams, tokens, 8 SaaS sync connectors and Postgres. The docs pitch the tool as "intentionally small", but the feature surface says otherwise. 125 open items, most of them design tickets for cron (see below).
- No git-carried state. Tasks don't travel with the branch or the PR, and history stays out of code review. That is a deliberate trade, and it is the main thing ticket does differently (markdown mirror in `docs/tasks/` plus merge driver).
- The daemon is mandatory. `go install` builds have no web UI.
- `kata agent setup` is unreleased, and a lot of the docs describe `main`, not the latest release.

## Most-requested features (GitHub issues)
Reactions are effectively zero: no open issue has a 👍. Source: `gh api repos/kenn-io/kata/issues?state=open` sorted locally by `reactions.+1`, queried 2026-11-14. The most-commented open issues are maintainer design tickets, nearly all about cron:

| # | 👍 | 💬 | Ask |
|---|---|---|---|
| [#658](https://github.com/kenn-io/kata/issues/658) | 0 | 4 | Cron jobs, runs and workflows TUI |
| [#824](https://github.com/kenn-io/kata/issues/824) | 0 | 2 | Show cron execution evidence; runtime eligibility advertisements |
| [#837](https://github.com/kenn-io/kata/issues/837) | 0 | 1 | Cron adapter conformance semantics |
| [#833](https://github.com/kenn-io/kata/issues/833) | 0 | 1 | Cron structured run summaries and peer negotiation |
| [#830](https://github.com/kenn-io/kata/issues/830) | 0 | 1 | Validate a cron job/workflow without saving |

Read: users aren't steering the roadmap through issues, and the maintainers are pushing kata toward scheduled agent work ("cron").

## Implications for ticket
- kata is the **most direct new competitor**: the same audience (beads refugees, solo devs plus agents), the same core loop (search → claim → work → close), with short hash-style ids, a TUI and a web UI, semantic search, and a managed agent contract. It is a heavyweight project with a well-known author, a fast release cadence (29 releases in ~5 months) and 520★ in 6.5 months.
- **Differentiate on git-native state.** kata puts state in a service and ticket puts it in the repo (SQLite + markdown mirror + merge driver). ticket's pitch should say this outright: tasks review, diff and branch with the code, and there is no daemon.
- **Worth adopting**:
  - (a) evidence-bearing close (`ticket task <id> close --test <cmd> --commit <sha>`), surfaced in the web UI and in `brief` [moderate]
  - (b) idempotency keys on `task new` [trivial]
  - (c) one canonical contract body shared by AGENTS.md and any SessionStart hook output [trivial]
  - (d) RRF fusion of FTS and embeddings, if `similar`/search is still vector-only [moderate]
  - (e) if ticket ever adds MCP, copy kata's progressive loader pattern
- kata's `notify --to` attention signal is close to ticket's questions inbox, but the questions loop is richer (a structured question and answer). Keep it as a differentiator.

## Sources
- https://github.com/kenn-io/kata (GitHub API, 2026-11-14: 520★, MIT, Go, created 2026-04-30, pushed 2026-11-14; releases v0.5.0 2026-06-23 → v0.23.0 2026-11-09)
- https://katatracker.com/docs/
- Shallow clone (scratchpad): README.md, docs/guide/concepts.md, docs/guide/web-ui.md, docs/guide/semantic-search.md, docs/workflows/agents.md, docs/workflows/gated-workflows.md, docs/reference/mcp.md (progressive catalog table), docs/changelog.md
- https://github.com/wesm/kata/wiki (search result; the repo now redirects to kenn-io)
