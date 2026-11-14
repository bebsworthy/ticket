# Kanzo — research report

- **Status line**: https://github.com/emanuele-em/kanzo · AGPL-3.0 · Rust (rmcp 3.9, SQLite bundled; the SPA is a single hand-written `src/app.js` of ~2.1k lines plus `index.html`, served from the binary) · created **2026-10-25**, last push 2026-11-11, **1,191 stars in ~3 weeks**, 99 forks, 12 open issues · 11 releases, v0.1.0 (2026-10-26) → **v0.4.2 (2026-11-11)** · ~8.9k lines total in `src/` · install: curl/PowerShell installer (GitHub-attested), `cargo install kanzo`; listed in the MCP registry as `io.github.emanuele-em/kanzo` · single main author (emanuele-em + "Emanuele Micheletti" ≈ 87 of the last 100 commits; the rest are drive-by contributors) — VERIFIED (shallow clone: README, src/schema.sql, src/mcp.rs, src/store.rs; GitHub API, 2026-11-14). Third-party write-ups: https://noted.lol/kanzo/, https://hermes-ai.net/news/kanzo-gives-coding-agents-a-shared-open-source-kanban-board-in-4mb/ (not read in full).

## What it is
"A kanban board in your browser and an MCP server in one 4.7 MB program, so you and your coding agents work on the same tasks." It is aggressively minimal: run `kanzo`, and the board opens at `localhost:4242` with all state in `~/kanzo/kanzo.db`, one board for **all your projects**. "You never edit a file." Humans use the board, agents use MCP, scripts use the CLI. Every README section opens with a "Just ask your agent: …" tip; the product assumes the agent will do the setup.

## Data model & core concepts
- `projects` (slug, name, a unique **git `repo`** URL) → `tasks` (title, description, status = column, `position REAL` for ordering, timestamps) → `comments` (author, body). Later migrations add tags, URL, images, a `human` flag and `waits_on` dependencies (see README; only schema v1 was read).
- Refs look like `api#12`: the project slug plus an autoincrement integer, unique per machine. Ids are not hash ids, because there is one central DB.
- **Change counter**: SQLite triggers on every insert, update and delete bump `meta.changes`, and the board polls it. This is how MCP writes from another process show up live. It is very cheap and very robust.
- Statuses are fixed columns: optional `backlog`, then `todo`, `doing`, `review`, `done`. **Backlog** is a column agents leave alone until a human promotes the task to `todo`.

## Human UX — features & delight
- Keyboard: `n` new task, `/` or `⌘K` searches all projects, `f` filter (`↵` saves the filter as a chip), `Tab` to the description, `⌘↵` save and close.
- **GitHub-style filter grammar**, shared by the board, search and the MCP `filter` arg: `tag:`, `status:`, `project:`, `title:`/`description:`/`comment:`, `id:`/`comments:>2`/`images:1..3` ranges, `created:`/`updated:` dates, `is:human`, `is:waiting`, `has:`/`no:`, and `-` negation. Qualifiers turn blue as you type.
- Multi-select by ⌘-click or marquee drag, then bulk move, tag or delete; drag one card and the selection follows. A list view with sort and group.
- **Human tasks**: mark a task Human and agents skip it. A person filter shows only those tasks.
- Paste images into tasks and comments. `file:///` links open in your editor (configurable). A task URL (usually its PR) opens from the card.
- PWA install (`⌘1–⌘9` switch projects). Updates are offered in the sidebar and installed with one click. English and Chinese UI.
- **Multi-machine with zero config**: `kanzo share on` / `kanzo join <ip>` puts other machines (and their agents) live on one board over LAN or Tailscale, with no logins. Alternatively, `kanzo sync` commits `~/kanzo` to a private git repo and pushes or pulls it, asking which side wins on conflict.
- Performance claims (README, M4): 3 ms start, 5 MB RAM idle, a 3,000-task board loads in 17 ms. **Tool list ≈ 1,000 tokens once per session; replies 10–60 tokens of plain text.**

## Agent / AI integration
- MCP only (stdio `kanzo mcp`, or HTTP at `/mcp` on the running board): `list_projects`, `create_project`, `link_repo`, `list_tasks`, `show_task`, `add_task`, `update_task`, `add_comment`, **`next_task`** ("Take the top todo task, move it to doing and show it"), and `delete_task`.
- **Project inferred from the git remote** of the agent's working folder, so no config file is needed in the repo.
- The **server instructions** string, injected through MCP's `instructions` field, is the whole agent contract: "Keep it current unasked: doing when you start a task, comments on what you did, review when you finish or get stuck, url for a PR you opened. **On review, comment how to resume this session.** Leave done and human tasks to the user."
- `next_task` skips tasks that wait on others and human tasks, and returns a one-line reason when nothing is ready ("Nothing ready in todo for api: 2 tasks wait on others.").
- Replies are plain text, not JSON, to save tokens. Properties hidden in Settings are also left out of what agents receive.

## Standout ideas
1. **The resume-the-session comment on `review`**: the agent leaves the exact command to resume its Claude/Codex session on the card. This is a cheap, high-value hand-off.
2. **Trigger-bumped change counter** for live UI updates across processes, with no file watcher and no pub/sub.
3. **One filter grammar** for the human search box, saved chips and agent tool args.
4. **Agent-proof Backlog column plus the Human flag**: two ways for humans to fence work off from agents.
5. **Token budget as a feature**: the README publishes how many tokens the tool list and the replies cost.
6. **Share/join a live board** across machines with two commands.

## Weaknesses
- **No in-repo state**: tasks don't travel with the code, branch or PR, there is no markdown mirror, and `kanzo sync` versions the whole home DB rather than per-project files. `kanzo export` to Markdown/JSON is the only plain-text path.
- One global DB across machines and projects, with integer ids, means no offline concurrent edits between machines. Conflict resolution is "pick a side".
- AGPL-3.0 may put off some adopters. There is no auth: sharing is "only on a network you trust".
- Very young (3 weeks) with a bus factor of one. No questions or decision loop, no acceptance criteria, no `brief`/context-pack; it is deliberately a board.

## Most-requested features (GitHub issues)
Reactions are near zero (max 1 👍). Source: `gh api repos/emanuele-em/kanzo/issues?state=open` sorted locally, queried 2026-11-14.

| # | 👍 | 💬 | Ask |
|---|---|---|---|
| [#54](https://github.com/emanuele-em/kanzo/issues/54) | 1 | 0 | Optional optimistic concurrency (compare-and-swap) for task edits |
| [#55](https://github.com/emanuele-em/kanzo/issues/55) | 0 | 2 | Atomic status-with-comment hand-offs and human escalation (`update_task` + `comment` in one transaction) |
| [#53](https://github.com/emanuele-em/kanzo/issues/53) | 0 | 0 | Retry-safe MCP mutations with optional request ids |
| [#32](https://github.com/emanuele-em/kanzo/issues/32) | 0 | 1 | New DB backends |
| [#59](https://github.com/emanuele-em/kanzo/issues/59) | 0 | 0 | Illegal instruction on the musl x86_64 release (old Celeron NAS) |

The community asks are all about **agent-write safety**: CAS, atomic hand-off and idempotent retries. kata's idempotency keys answer the same need.

## Implications for ticket
- Kanzo shows that the **"tiny Rust binary + embedded board + agent tools"** pitch can draw >1k★ in weeks. ticket has the same architecture plus more depth (questions loop, brief, similar, mirror), so the gap is positioning and first-run polish, not capability.
- **Worth adopting**:
  - (a) a "resume this session" convention: when an agent moves a task to review, or asks a question, it records its session-resume command, and the UI shows it as a copy button [trivial]
  - (b) one shared filter grammar for the palette, the board filter and `ticket task list --filter` [moderate]
  - (c) a "human-only" marker that excludes a task from `ticket next` [trivial]
  - (d) atomic status+comment updates in `task update` JSON, which ticket's stdin-JSON update may already allow; verify [trivial]
  - (e) publish token costs for `brief`/`next` output in the README [trivial]
- Kanzo's git-remote → project inference is a nice zero-config touch for `ticket`'s project registry.

## Sources
- https://github.com/emanuele-em/kanzo (GitHub API, 2026-11-14: 1,191★, AGPL-3.0, Rust, created 2026-10-25, pushed 2026-11-11; releases v0.1.0 2026-10-26 → v0.4.2 2026-11-11)
- Shallow clone (scratchpad): README.md, CHANGELOG.md, src/schema.sql, src/mcp.rs (tool list, `instructions!` macro, `next_task`), src/store.rs
- https://github.com/emanuele-em/kanzo/issues/54, /55
- https://noted.lol/kanzo/ · https://glama.ai/mcp/servers/rysva6pxj3 (search results; not read in full)
