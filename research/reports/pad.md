# Pad — research report

- **Status line**: https://github.com/PerpetualSoftware/pad · Apache-2.0 · Go (Cobra CLI → REST `internal/server` → `internal/store`, SQLite by default, Postgres + Redis in cloud mode) + **embedded SvelteKit 2 / Svelte 5 SPA** (`embed.go` embeds `web/build`) · created 2026-03-26, last push 2026-11-14, **207 stars**, 26 forks, 22 open issues · **64 releases**, v0.0.1-rc.1 (2026-04-27) → **v0.20.0 (2026-11-11)** · install: `brew install PerpetualSoftware/tap/pad`, Docker (ghcr, cosign-signed), Nix flake · commercial sibling **Pad Cloud** (https://app.getpad.dev) · docs https://getpad.dev/docs — VERIFIED (shallow clone: README, CLAUDE.md, skills/pad/SKILL.md, internal/ layout; GitHub API, 2026-11-14).

## What it is
"Project Management for the agent era." It is a single binary with a CLI, a web UI (`localhost:7777`) and an agent skill, all backed by local SQLite. Of the new entrants it is the **closest architectural sibling to ticket**: Go instead of Rust, but the same single binary with an embedded Svelte SPA, local SQLite, a CLI-first agent interface and a skill installer. The difference is ambition: Pad is a full PM suite (typed collections, docs, plans, playbooks, real-time co-editing) with a hosted upsell, not a lean tracker.

## Data model & core concepts
- **Workspaces → Collections → Items.** Collections are typed with a JSON schema (select, text, date, number, url, relation, checkbox fields). Items carry structured `fields` plus a markdown `content` body. Parent/child links drive progress roll-ups.
- Built-in collections: **Tasks, Ideas, Plans, Docs, Conventions, Playbooks**. You can add your own (`pad collection create "Bug Reports" --fields "severity:select:…"`). Refs are per-collection sequences (`TASK-5`, `BUG-12`). Items can move between collections, with field migration.
- **Conventions** are trigger-scoped rules (`trigger=on-task-complete`, `scope`, `priority=must`). **Playbooks** are multi-step workflows with an optional `invocation_slug` (`/pad ship PLAN-42`).
- `note` and `decide` append structured **implementation-note** and **decision-log** entries to an item. These are "addressed to the record", unlike comments, which are addressed to a person.
- **Leases**: `pad item claim` takes a 15-minute lease (default; `--ttl`), held under a session worker id minted by `pad session register`. `next`/`ready` skip items another worker has leased.
- Versioned history with attribution; a Yjs collab relay (`internal/collab`) for live co-editing; webhooks; ICS export; reminders and schedules.
- **No markdown mirror in the repo.** State lives in `pad.db`, with an automatic pre-migration snapshot (`pad.db.pre-<version>`). Items can be exported and imported.

## Human UX — features & delight
- Board, list and table views with drag-and-drop; `j`/`k`/Enter/Esc keyboard navigation and a `⌘K` search; dark and light themes.
- A Tiptap rich-text editor with markdown, auto-save and **real-time co-editing**. `[[Title]]` **wiki-links** between items, with backlinks.
- A **dashboard** with active work, plan progress, "what needs attention" and "what to do next". `internal/needs` ranks attention items by age, importance or simplicity.
- Real-time push: an agent's terminal write appears in the browser instantly (SSE).
- Claude Code plugin with **`/pad-pane`**, a live side panel in Claude Desktop's Code tab (needs Claude Code ≥ 2.1.287), plus live item notifications.

## Agent / AI integration
- **Skill-first**: `pad agent install` auto-detects Claude Code, Cursor, Windsurf, Codex, OpenCode, Copilot, Amazon Q and Junie, and installs the `/pad` skill. Non-Claude tools get a *compact dispatcher* that loads detailed guidance by topic (`pad agent guide`) "keeping routine turns small".
- **`/pad onboard`**: a canonical playbook that interviews the user, inspects the codebase and its build/test/CI setup, and *adapts the workspace's collections, conventions, roles and playbooks to the project*.
- **Context brief** (`pad item context <ref> --intent implement`): the item with its `seq`, its parent chain with parsed acceptance criteria, matching conventions (trigger + always-on + role-scoped), matching playbooks, dependencies, decisions and linked items, **in relevance order within a size budget** (`--budget`, default 40,000 chars). Anything that doesn't fit is listed under `omitted` by ref, never silently cut, and `conflicts` flags things like an open blocker or an open item under a closed parent.
- **Anchored body patches**: `pad item patch <ref> --old "…" --new "…"`. Each anchor must occur exactly once; the command prints a diff and a patch id; `--undo <patch-id>` reverses it. Whole-body writes are guarded with `--expected-seq` (CAS). `--op-key` gives idempotent retries for create, comment, note, decide and patch.
- **Agent naming and provenance**: `pad session register --agent rook`, `.pad.toml agent_name`, `PAD_AGENT`, or the detected runtime. Writes display as `reviewer (via Dana)`. The README admits a self-declared name "labels a trail rather than proving who acted".
- **MCP**: 11 resource×action tools (`pad_item` alone has ~45 actions: create, claim/release, deps, context, decide, schedule-*, link-pr, patch…) plus `pad://` resources. The tool surface is **versioned** (`tool_surface_version: "0.116"`, advertised in the handshake), and errors come back as structured envelopes from a closed code list ("branch on `code`, not message text"). `pad mcp install <client>` writes each client's native config. A remote OAuth MCP is available on Pad Cloud.
- Optional LLM-backed **playbook matching** (`pad playbook match`) that only ever *offers* to run a match, never auto-runs it.

## Standout ideas
1. **Budgeted context brief with an explicit `omitted` list and `conflicts`.** It is ticket's `brief` with a stronger completeness contract.
2. **`note` vs `decide` vs comment**: separate record-addressed implementation notes and a decision log from person-addressed conversation.
3. **Anchored `patch` with undo**, plus `--expected-seq` CAS, for safe partial body edits by agents.
4. **Conventions as trigger-scoped data** that get injected into the brief, so the agent gets only the rules relevant to its intent.
5. **`/pad onboard`**: the agent configures the tracker for the repo it is in.
6. **Versioned MCP tool surface plus closed error-code taxonomy**, the same kind of frozen contract as ticket's golden CLI.

## Weaknesses
- **Breadth and complexity**: collections, docs, playbooks, roles, chat, schedules, reminders, Yjs co-editing, Postgres/Redis, OAuth, billing (`internal/billing`). It is a lot for a solo developer, and the skill file itself is long and dense (BUG/TASK refs inline).
- No git-carried state. Data lives in SQLite with export/import, and a move to the cloud happens by export.
- First-run auth flow (admin bootstrap token) adds friction compared to ticket's zero-setup start.
- Low star count relative to engineering effort (207★ for 64 releases), so traction is modest. There is an r/getpad subreddit (not checked).

## Most-requested features (GitHub issues)
Reactions are zero across open issues. Source: `gh api repos/PerpetualSoftware/pad/issues?state=open`, sorted locally, queried 2026-11-14. The most-discussed:

| # | 👍 | 💬 | Ask |
|---|---|---|---|
| [#879](https://github.com/PerpetualSoftware/pad/issues/879) | 0 | 2 | CLI: multiple identities per server (`PAD_TOKEN` override, named credential profiles) |
| [#1154](https://github.com/PerpetualSoftware/pad/issues/1154) | 0 | 2 | Replace the `⌘\` shortcut with `[` |
| [#1047](https://github.com/PerpetualSoftware/pad/issues/1047) | 0 | 2 | Direction: native cross-workspace rollup, or CLI fan-out? |
| [#2509](https://github.com/PerpetualSoftware/pad/issues/2509) | 0 | 1 | Touch: "Remove link" too close to "Open link", with no undo |
| [#2508](https://github.com/PerpetualSoftware/pad/issues/2508) | 0 | 1 | iOS Safari zooms on field focus |

## Implications for ticket
- Pad proves the **Svelte-SPA-in-a-binary + skill installer** recipe is shared ground. ticket is not alone in that design, so differentiation has to come from git-native state, the questions loop and leanness.
- **Worth adopting**:
  - (a) give `ticket brief` a **budget plus an `omitted:` list** and a `conflicts:` section (open blocker, open child under a closed parent) [moderate; brief output is a frozen contract → goldens + `MD_FMT_VERSION`]
  - (b) a `decide` entry type, a decision log on the task that is separate from comments and questions. It pairs naturally with ticket's questions loop: an answered question becomes a decision [moderate]
  - (c) `--expected-seq`/CAS on `task update` [moderate]
  - (d) an onboarding prompt/skill that tailors statuses and conventions to the repo [trivial–moderate]
- ADR 0001 (anchored-comment editor) overlaps with Pad's anchored `patch`. Pad's "anchor must match exactly once, print diff, undo by id" contract is a good reference.

## Sources
- https://github.com/PerpetualSoftware/pad (GitHub API, 2026-11-14: 207★, Apache-2.0, Go, created 2026-03-26, pushed 2026-11-14; 64 releases, latest v0.20.0 2026-11-11)
- https://getpad.dev/docs · https://getpad.dev/mcp/local (linked from README; not fetched)
- Shallow clone (scratchpad): README.md (MCP catalog table, CLI reference), CLAUDE.md (architecture/layout), skills/pad/SKILL.md (claim/lease, patch, context brief, note/decide), internal/needs/cursor.go
