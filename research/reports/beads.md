# Beads (bd) — research report

- **Status line**: https://github.com/gastownhall/beads (originally `steveyegge/beads`; moved to the `gastownhall` org, Gas Town / gascity ecosystem) · MIT · Go (single binary; embeds the Dolt storage engine in-process; npm/PyPI wrappers exist for distribution) · **28,732 stars, 1,942 forks, 1,797 open issues+PRs (1,073 issues / 724 PRs); created 2025-10-12; latest stable v1.3.4 (2026-11-04), v1.4.0-rc.2 prerelease (2026-11-13); last push 2026-11-14 (very active — 879 commits on `main` since 2026-08-28; 16,341-line CHANGELOG)** · Docs at https://beads.gascity.com/ · Install: `brew install beads`, `npm install -g @beads/bd`, curl install script, winget, AUR. Originally verified at commit `71377f2` (2026-08-27); **refreshed 2026-11-14** via GitHub API + shallow clone at `8cdfa79` (2026-11-13). (Aug figure "797 open issues" was GitHub's `open_issues_count`, which includes PRs — compare against 1,797, not 1,073; unverified that the Aug number was the combined count.)

## What it is

Beads (`bd`) is a **distributed graph issue tracker whose primary user is an AI coding agent**, created by Steve Yegge and announced in October 2025 ("Introducing Beads: A coding agent memory system"). The pitch: agents lose plans and context in ad-hoc markdown TODO files, PLAN.md sprawl, and chat history; Beads replaces that with a persistent, queryable, dependency-aware graph of work in a **version-controlled SQL database (Dolt)** living in `.beads/` inside your repo. Yegge frames it as "an instant memory and planning upgrade for AI coding agents" — the origin story is an agent that spontaneously built a bespoke SQL issue tracker with a rich CLI in ~12 minutes, which Yegge took as a signal that this is what agents *want*.

It went explosively viral: ~26.7k stars in ~10 months (28.7k by 2026-11-14 — growth has slowed to ~700/month), its own HN thread (111 points / 68 comments, Nov 2025), and three follow-up Yegge essays ("Beads for Blobfish" — the agent-first design inversion; "Beads Best Practices"; "Beads Blows Up" — the adoption wave). Dogfoods itself: the repo's own issues live in `.beads/` and are mirrored as `issues.jsonl` in the repo.

Key positioning quote (FAQ): GitHub Issues/Jira "excel for human teams working in a web UI... Beads excels for AI agents that need offline, version-controlled task memory with graph semantics and deterministic queries." Yegge also candidly admits the inversion: "It's a crummy architecture (by pre-AI standards) that requires AI in order to work around."

## Data model & core concepts

**Issue fields** (`internal/types/types.go`, `docs/core-concepts/issues.md`): `id`, `title`, `description`, `type`, `status`, `priority`, `labels`, `assignee`/`owner`, `created_at/created_by`, `updated_at`, dependency/dependent counts, comment count, `original_id` (migration), epic progress fields.

**IDs — hash-prefixed, adaptive**: `bd-a1b2` style, derived from title + timestamp + salt, so two agents/branches can create concurrently with zero collisions on merge ("no coordination needed"). Length is **adaptive** by birthday-paradox math: 4 chars 0–500 issues, 5 chars 501–1500, 6 chars 1501+ (grows up to 8), configurable `max_collision_prob` (default 25%). Prefix configurable per project (`bd config set id.prefix myproject`). Collisions auto-resolve with disambiguators. **Hierarchical IDs** for epic children: `bd-a3f8e9.1`, `bd-a3f8e9.1.1` (up to 3 levels). Partial-ID and fuzzy-title matching in `bd show`.

**Types**: core five `bug | feature | task | epic | chore`, plus `decision`, `message` (threaded agent messaging with `--thread`), `molecule` (internal), `gate`, `spike`, `story`, `milestone`, `event` (`internal/types/types.go:710-728`).

**Priorities**: P0 critical → P4 backlog (exact same ladder as `ticket`).

**Statuses**: built-ins `open, in_progress, blocked, deferred, hooked, closed` + project-custom statuses via `status.custom` (`bd statuses`).

**Dependencies — typed graph** (`docs/core-concepts/dependencies.md`):
- Blocking (drive `bd ready`): `blocks` (default), `parent-child` (children blocked when parent blocked), `conditional-blocks` (B runs only if A fails), `waits-for` (fan-in aggregation).
- Non-blocking (annotations): `related`, `tracks`, **`discovered-from`** (found during work on another issue — explicitly called out as agent-specific semantics), `caused-by`, `validates`, `supersedes`.
- Cycles rejected **at write time** (`bd dep add` checks) plus `bd dep cycles` audit.
- **Cross-repo deps**: `bd dep add local-issue external:other-project:remote-issue` — always block, checked at query time.
- **Gates**: issues of type `gate` whose unblocking condition is external: `gh:pr` (PR merged), `gh:run` (CI green), `timer` (elapsed), `bead` (cross-rig issue closed), `human` (manual `bd gate resolve`). Wired into the graph like any dep — bridges "issue closed" vs "code actually merged".

**Graph links** (`docs/core-concepts/graph-links.md`): `relates-to` (see-also), `duplicates` (`bd duplicate X --of Y` auto-closes X with `duplicate_of`), `supersedes` (`bd supersede old --with new`), `replies-to` (message threading).

**Dedup**: `bd duplicates` finds exact content matches; `bd find-duplicates` does semantic dedup — mechanical Jaccard similarity (free, default) or LLM-judged pairs (`--method ai`, Anthropic key, mechanical pre-filter first).

**Visualization**: `bd dep tree --format mermaid`; `bd graph` layered DAG (`--dot` Graphviz, `--html` interactive D3, `--box` ASCII); layers = parallelizable waves.

## Human UX — features & delight

Beads is **CLI-only — no bundled web UI or TUI** (still true at v1.3.4/v1.4.0-rc.2; since v1.3.0 there is an HTTP API server, `bd serve`, but it is an API for agents/orchestrators, not a human UI; community TUIs exist, e.g. discussion #4932). (The repo lives in the Gas Town ecosystem where an orchestrator (`gt`) supplies UI/mail; `bd mail` *delegates* to it.) Human affordances that exist:

- **`bd human`**: a deliberately tiny help menu of the ~15 commands humans need (out of 70+), plus a `human`-labeled bead queue: `human list / respond <id> / dismiss / stats` — a lightweight inbox where agents ask humans things and humans answer by comment-and-close. This is their analog of `ticket`'s question-inbox.
- **Review via git**: JSONL export refreshed by pre-commit hook lands issue changes in the same commit as code; `bd doctor` detects orphaned issues (work committed under `(bd-abc)` but issue never closed). Commit-message convention `Fix auth bug (bd-abc)` ties history to issues.
- **Terminal polish**: styled output with a stated design system (no emoji — `○ ◐ ● ✓ ❄` glyphs + colored P0–P4 labels), automatic pager, `bd show` includes the audit trail.
- **Bidirectional sync to human trackers**: `bd github push/pull/sync` (GitHub Issues), plus Jira and Linear integrations (`internal/jira`, `internal/linear`, `internal/notion`) — the story is "agents work in beads, humans keep their Jira/GitHub board."
- **Graph visuals** (mermaid/dot/D3/HTML exports) are the closest thing to a dashboard.
- Community dashboards exist (Reddit shows several `bd`-like web dashboards), but nothing ships in-binary.

Delight: the whole thing is opinionated about agents-first ergonomics — `--json` everywhere, fuzzy ID matching, ready-queue as the default view, and self-describing docs generated from `bd help --doc <cmd>` so CLI help, website, and agent context can't drift.

## Agent / AI integration (the heart of this report — be detailed)

This is the product's center of gravity, and it is far deeper than "a CLI agents can call":

1. **Onboarding as an agent-aware act.** `bd init` creates the DB **and writes/updates `AGENTS.md`**, and installs Claude/Codex integrations by default (`--skip-agents`/`--stealth` to opt out). `bd setup <recipe>` has first-class recipes for **14+ tools**: claude (`.claude/settings.json` hooks + managed `CLAUDE.md` section), cursor (`.cursor/rules/beads.mdc`), gemini (hooks + `GEMINI.md`), copilot, codex (skill in `.agents/skills/beads/` + hooks), factory, mux, opencode, aider, junie, windsurf, cody, kilocode, kiro. One `AGENTS.md` serves all AGENTS.md-aware tools.
2. **Managed instruction sections.** Inserted sections are wrapped in `BEGIN/END BEADS INTEGRATION v:1 profile:full hash:19cc25d9` markers carrying version+profile+content-hash, so `bd setup --check` can report missing/stale/current, installs are idempotent, and `--remove` deletes only the managed section. (Directly relevant to `ticket`'s own `<!-- ticket:skill -->` block.)
3. **Two template profiles**: `minimal` (pointer to `bd prime`, ~60% smaller — used for hook-enabled agents) vs `full` (complete command reference for AGENTS-first agents).
4. **Policy profiles — graduated agent git authority**: `conservative` (track work, report changes, **no commit/push without approval** — default), `minimal`, `team-maintainer` (agent may close, gate-check, commit, `bd dolt push`, `git push`). Set via `bd config set agent.profile` or `BD_AGENT_PROFILE`; layered under hard per-branch checks (stealth, ephemeral branch, `no-push`). This is explicit, auditable authorization for what an agent may do at handoff.
5. **`bd prime` — session priming as the single source of truth.** Prints ~1–2k tokens of workflow context (or ~50 tokens if an MCP server is detected), injected by a **SessionStart hook** (`bd prime --hook-json` for the JSON envelope Claude Code/Gemini/Codex expect). Crucially the hook re-fires **after context compaction** — "no separate compaction hook is needed" — which is their direct answer to agent amnesia. Overridable per-project via `.beads/PRIME.md`; `--memories-only` for compact hook contexts.
6. **Persistent project memory.** `bd remember "insight" [--key k]`, `bd recall`, `bd memories [search]` — a queryable memory table (not a MEMORY.md file); `bd prime` injects memories into every session. The docs' minimal AGENTS.md snippet literally says: "Use `bd remember` for persistent project memory; **do not create MEMORY.md files**."
7. **The ready-queue work loop** (the README's core mermaid): `bd create` → `bd ready` (open, non-blocked, not claimed/deferred/hooked) → `bd update --claim` (atomic assignee+status) → `bd close` → blockers auto-release. `bd ready --claim --json` atomically claims the first claimable issue; `--mol`, `--gated`, `--explain` (dependency-aware "why is this ready/blocked" reasoning), filters by priority/label/assignee/type, `--sort oldest`.
8. **Molecules, formulas, wisps, swarms** (`docs/workflows/`): a *molecule* is an epic with execution semantics — children flow through `bd ready` as dependency-ordered steps, parallel by default; `bd mol pour <proto> --var version=1.0.0` instantiates a reusable *formula* (`bd cook release.formula.toml`); `bd mol distill` extracts a formula from an ad-hoc epic; `bd mol current/stale` track position. *Wisps* are **ephemeral molecules** (`--ephemeral`, `phase="vapor"`): operational scratch work (release checklists, patrols) excluded from federation/sync by default and garbage-collected by `bd purge` / `bd mol wisp gc`; `bd mol squash` promotes a durable finding to a persistent bead. *Swarm* (`bd swarm create <epic>`) wraps an epic for multi-agent parallel execution with a coordinator slot.
9. **Multi-agent coordination** (`docs/multi-agent/`): atomic claim as the only locking primitive; assign/handoff via comments; **merge slots** for serializing conflict-prone work; federation (peer-to-peer Dolt remotes over DoltHub/S3/GCS/SSH) with **data-sovereignty tiers T1–T4** (public → org → pseudonymous → anonymous) and type-level exclusion (wisps excluded by default); bucket federation for two machines sharing one S3/GCS bucket.
10. **Agent forensics.** `prepare-commit-msg` git hook adds an **`Agent-Signature:` trailer** (model, reasoning effort) to agent-made commits (docs/engdocs/AGENT_SIGNING.md); the events journal records **who** performed each mutation (actor column; shipped in v1.3.0 as part of the durable, opt-in events journal — see "Changes since Aug 2026").
11. **Compaction / graceful decay.** `bd admin compact` summarizes old closed issues to reclaim context and space, designed **agent-driven by default**: `bd compact --analyze --json` exports candidates; the agent writes summaries; `bd compact --apply --id bd-42 --summary` applies — no API key needed in the loop (a legacy `--auto` mode uses `ANTHROPIC_API_KEY`). Tier 1 = closed ≥30 days, ~70% reduction; "permanent graceful decay — original content is discarded."
12. **JSON contract**: every command has `--json`; a versioned envelope (`{"schema_version":1,"data":...}`, `BD_JSON_ENVELOPE=1`, default in v2.0) with truncation `pagination` (`returned/total/truncated`) — a documented stability contract with consumer guidelines.
13. **MCP server**: `beads-mcp` on PyPI; `bd prime` auto-detects MCP and shrinks its output accordingly.
14. **Hook hardening for agents**: `bd init --quiet` for non-interactive agents; `bd doctor`; `bd onboard` prints a paste-able snippet for unsupported agents; `--stealth` mode runs the tracker without committing anything to a shared repo.

## Ops & architecture notes (dolt, sync, files)

- **Two Dolt modes** (`docs/architecture/dolt.md`): **embedded** (default) — the Dolt engine is linked into the `bd` binary (Go, via `go.mod` pin at upstream v2.2.0), data in `.beads/embeddeddolt/`, single writer, file-locked, no server; **server** (`bd init --server`) — external `dolt sql-server` in `.beads/dolt/` for multiple concurrent writers. Standalone `dolt` CLI is only needed for server mode; **pinned to 2.2.0** through the 1.3.x line (v1.3.2 notes: "embedded Dolt engine is unchanged (Dolt 2.2.0)"); **v1.4.0-rc requires Dolt ≥ 2.6.0** for any server/CLI and `main`'s `go.mod` now pins a 2026-10-23 Dolt commit. Original justification for the pin (Dolt 2.3.0 regressed `DOLT_RESET('--hard')` on ~3% of fresh DBs — a nice example of pinning discipline, and a warning about coupling your tracker to a fast-moving DB).
- **Sync = Dolt remotes on the git host.** `bd init` auto-wires `git remote get-url origin` as Dolt remote `origin`; history publishes under `refs/dolt/data` (separate from source branches); `bd dolt push/pull` sync; `bd bootstrap` clones Dolt history on fresh machines. Cell-level merge, native branching, one Dolt commit per write.
- **`.beads/issues.jsonl` is an export, NOT the source of truth** (a deliberate, documented demotion from the early pre-Dolt era): refreshed by the pre-commit hook (throttled 60/s per write) "for viewers and interchange"; import is upsert-only and cannot infer deletions. This was the original git-native story; Dolt replaced it as the sync channel.
- **Files**: `.beads/embeddeddolt/` or `.beads/dolt/` · `.beads/issues.jsonl` · `.beads/config.yaml` (+ `config.local.yaml` uncommitted overrides; config precedence user→project→`BEADS_DIR`; some settings live *in the DB* via `bd config`) · `.beads/hooks/` · optional `.beads/PRIME.md` · `.beads/formulas/`.
- **Lifecycle/maintenance**: schema version guard at open (actionable error if a newer binary migrated the DB — mirrors `ticket`'s needs-attention philosophy); `bd migrate` by exactly one designated clone then push, others `bd bootstrap`; `bd compact` squashes old Dolt commits (cherry-picks recent), `bd flatten` full squash, `bd compact --dolt` GC, `bd prune`/`bd purge`/`bd backup`; events journal (`bd events tail/export`) with actor.
- **Git hooks**: `bd hooks install` → pre-commit (JSONL refresh), post-merge/post-checkout (JSONL fallback import with warning), pre-push, prepare-commit-msg (agent trailers); section-marked to coexist with user hooks.
- **Legacy note**: pre-0.50 versions used plain SQLite; `bd migrate --to-dolt` was removed in v0.58 and replaced by a JSONL→Dolt migration script. As of v1.3.0, **Dolt is the only backend** — `sqlite`/`postgres`/`mysql` are "recognized-and-rejected" names; `bd migrate legacy-sqlite --source-db PATH` is a read-only JSONL extraction path (v1.3.0 release notes).
- **Proxied-server mode** (new topology, default in 1.3.0 per the v1.3.1 notes): `bd` runs/fronts a `dolt sql-server` itself; plus an experimental **HTTP backend** (`bd connect https://…`) where a workspace talks to a remote `bd serve` instead of a local DB (README "HTTP Backend (experimental)", with a documented divergence ledger). A community Rust/SQLite port (`beads_rust`) exists specifically for people who don't want Dolt.

**Why it went viral**: Yegge's audience + a crisp, felt pain point (agents forgetting plans across sessions/compaction), a memorable demo story (agent builds its own tracker in 12 minutes), genuine novelty (hash IDs + ready queue + DB-native sync), and the "Beads Blows Up" feedback loop. **Critiques** (HN item 46075616, r/ClaudeCode): README verbosity/hype ("AI-generated README" tone), "it's just a ticketing CLI" (fair — the value is the agent semantics), skepticism at "agents report they enjoy Beads" anthropomorphizing, reports of it interfering with agents' built-in task management, **complexity bloat** (70+ commands, molecules/formulas/wisps/swarms/federation — spawning "I replaced Beads with a simpler Markdown tracker" Show HNs), residual git-workflow friction complaints (mostly about the old JSONL era), the heavy Dolt dependency, and Yegge's own "crummy architecture that requires AI to work around" concession (human-hostile by design).

## Changes since Aug 2026 (refreshed 2026-11-14)

**Releases.** v1.3.0-rc.1 (08-31) → **v1.3.0 (2026-09-15)** → v1.3.1 (09-30) → v1.3.2 (10-24) → v1.3.3 (11-03) → **v1.3.4 (11-04, latest stable)** → v1.4.0-rc.1 (11-12) / **rc.2 (11-13)**. Release discipline changed: every release now goes through 1–3 RCs, cut from `release/*` / `hotfix/*` branches, with long operator-facing notes (v1.3.0's body is ~1,300 lines). Source: `gh release list -R gastownhall/beads`, https://github.com/gastownhall/beads/releases.

**v1.3.0 — the big one** (it is also the first tested release to carry the withheld 1.2.1 work; v1.2.1 was retracted and v1.2.2 was effectively v1.1.2 code, per the v1.3.0 notes):
- **HTTP API server `bd serve`**: 41 OpenAPI-specified operations (ready/list/claim/claimNext/close/batch*/deps/memories/events…), RFC 9457 `problem+json` errors with a frozen code vocabulary, keyset cursors, bearer-token file auth (`--auth-token-file`, hot-reloaded revocation), no TLS by design. Hand-written spec checked in, Go types generated, `make api-check` gate.
- **Work leases**: claims now expire (`lease_expires_at`, default TTL 5m) with `bd heartbeat`, `bd reclaim --older-than`, `bd unclaim`; replica-aware. Fixes "dead worker strands a bead `in_progress` forever".
- **Compare-and-set updates**: `bd update --if-assignee/--if-status`, distinct **exit code 13** for guard mismatch; `claim.pools` for dispatcher fleets.
- **`bd sync`**: pull → positive conflict detection → recompute `is_blocked` → push, exit codes 0/1/2 (conflict, halted)/3 (push-race)/4 (stuck dirty set); `bd conflicts list|show|resolve`.
- **Durable events journal** (`bd events tail --follow`, opt-in, clone-local, typed truncation error).
- **`--brief` / `--brief-deps`**: measured 93.4% / 89.3% smaller JSON on `bd ready`/`bd show` — framed as "the biggest lever on agent token cost".
- **Correctness**: dated `--until` defers never woke up (one deployment had 241 beads "silently dark"); `--label-any` was dropped by `bd ready --claim`. Both fixed.
- **Migrations**: ~28 crash-resumable migrations (schema v53→v66) on first run; shared Dolt servers are never auto-migrated (explicit `bd migrate schema` consent, `MIGRATION-FREEZE` exit 14).
- **Breaking**: `bd update --status <done>` enforces close policy; `bd search` includes closed by default; "last touched" no-ID fallback is interactive-only; **SQLite/Postgres/MySQL backends removed** (the notes attribute this to an "open-core split" — not further verified).
- Source: https://github.com/gastownhall/beads/releases/tag/v1.3.0

**v1.3.1–v1.3.4** (patches): proxied-server mode (the new default topology) gets backup, auto-commit and `bd show --watch`; fan-in race that hid ready work fixed; `bd purge --wisps-plane` retention sweep; two data-loss paths in that sweep and auto-backup fixed in 1.3.2; `.beads/.env` key allowlist (security) in 1.3.3, which broke Gas City's `GT_ROOT` and was hotfixed in 1.3.4. Go toolchain security rebuilds each time. Sources: release pages for v1.3.1, v1.3.2, v1.3.3, v1.3.4.

**v1.4.0-rc (in validation)**: **one-way schema upgrade to v74** ("bd 1.3.x and older refuse the database; going back means restoring a backup"); all Dolt servers and the `dolt` CLI must be ≥ 2.6.0; `bd github` stops on repo-lookup failure; known open issues listed in the release body. `main`'s Unreleased section (~5,700 lines) is dominated by the HTTP client backend (`bd connect`, public `backend/http` Go package), `bd versions <id>`, `bd show --comments-tail N`, `--if-revision` CAS, molecule capability tokens. Source: https://github.com/gastownhall/beads/releases/tag/v1.4.0-rc.2, `CHANGELOG.md` at `8cdfa79`.

**In design, not shipped**: **Memory Beads** (#5877, 132 comments — memories become first-class graph beads with links/provenance; implementation tracker #6535, status #7656), **Versioned Beads / history** (#5898, 66 comments; phases #6132/#6135/#6136), and **BDP**, a draft wire protocol for versioning, memory and federation (#6051, https://github.com/gastownhall/bdp). Also a Graph CLI spec (#6703, #7170).

**Health & governance.** Very active but **no longer Yegge-driven**: of 879 commits on `main` since 08-28, ~430 are by `julianknutsen`, 118 by `gascity-eddie[bot]`, then quad341, bee-ghosttrack, ecuthiell, vishnujayvel; `steveyegge` has 10 (GitHub commits API, author logins). Issue tracker is triaged with `kind/*`, `priority/*`, `pipeline/enrolled` labels; a lot of issues are now long design docs from heavy downstream users. Release cadence was itself a top complaint (discussion #4434 "More frequent version releases"; issues #4469, #4848; discussion #8029 "Merged but unreleased").

**Commercial/positioning shift.** Gas City (the company) markets Beads as the memory layer under its "software factory" platform and offers **Beads Team Server** — commercial, managed SaaS or self-hosted in your VPC, design-partner stage; Beads and Gas City stay free/OSS for solo use (https://gascity.com/, fetched 2026-11-14; no pricing listed). **Thoughtworks Tech Radar (Nov 2026) moved Beads from Assess to Trial**, noting 1.0, Dolt-only storage, HTTP API and work leases make it "heavier", and advising teams to pin one version per shared store (https://www.thoughtworks.com/en-au/radar/tools/beads). New community spin-offs: `myc` (SQLite task+memory layer that imports beads, discussion #6568), `bd gql` (#6849), a vim-style TUI (#4932). No new major HN thread found (HN Algolia was not reachable from this environment — unverified).

## Most-requested features (GitHub issues)

Reaction counts are low overall for a 28k-star repo; the loudest signals are **pain reports** rather than feature asks. Data: `gh api search/issues` sorted by `reactions-+1` and by comments, fetched 2026-11-14.

| # | Issue | 👍 | Comments | Ask | Status |
|---|---|---|---|---|---|
| 1 | [#2573](https://github.com/gastownhall/beads/issues/2573) | 37 | 23 | "Moving to dolt pretty much made beads unusable for me" — get back a light, git-native setup | closed (completed) 2026-05-22 |
| 2 | [#376](https://github.com/gastownhall/beads/issues/376) | 25 | 17 | Readable, human-written docs instead of AI-generated sprawl | closed (completed) |
| 3 | [#1321](https://github.com/gastownhall/beads/issues/1321) | 15 | 1 | OpenCode recipe for `bd setup` | closed, shipped |
| 4 | [#1856](https://github.com/gastownhall/beads/issues/1856) | 15 | 7 | Install script ships CGO-less binary; embedded Dolt fails | closed |
| 5 | [#2938](https://github.com/gastownhall/beads/issues/2938) | 10 | 19 | "Beads feels painful to use" — simpler UX | closed (completed) |
| 6 | [#3924](https://github.com/gastownhall/beads/issues/3924) | 8 | 9 | Codex hook subcommand missing from binary | **open**, P1 |
| 7 | [#408](https://github.com/gastownhall/beads/issues/408) | 6 | 2 | Visual Kanban (Vibe Kanban) integration | closed, not planned |
| 8 | [#3145](https://github.com/gastownhall/beads/issues/3145) | 5 | 2 | `bd setup opencode` should install a skill file | **open**, P3 |
| 9 | [#1361](https://github.com/gastownhall/beads/issues/1361) | 5 | 3 | Native sync with Claude Code task lists | closed, not planned |
| 10 | [#1835](https://github.com/gastownhall/beads/issues/1835) | 5 | 5 | Keep SQLite / no-DB mode | closed, not planned |
| 11 | [#949](https://github.com/gastownhall/beads/issues/949) | 5 | 7 | `bd upgrade` self-upgrade | closed; `cmd/bd/upgrade.go` exists |
| 12 | [#4051](https://github.com/gastownhall/beads/issues/4051) | 3 | 3 | `bd attachment` (files on beads) | **open**, P2 |
| 13 | [#4469](https://github.com/gastownhall/beads/issues/4469) | 3 | 2 | Cut releases from `main` more often | **open** (plus discussion [#4434](https://github.com/gastownhall/beads/discussions/4434), 4 upvotes) |
| 14 | [#3284](https://github.com/gastownhall/beads/issues/3284), [#5169](https://github.com/gastownhall/beads/issues/5169), [#5681](https://github.com/gastownhall/beads/issues/5681) | 2 each | 3 / 7 / 4 | `bd edit --all` via `$EDITOR`; make the `bd prime` MEMORY.md prohibition configurable; configurable claim-lease TTL | all **open** |

Most-discussed open feature threads (0 👍 but huge comment counts): Memory Beads [#5877](https://github.com/gastownhall/beads/issues/5877) (132), Memory implementation status [#7656](https://github.com/gastownhall/beads/issues/7656) (69), Versioned Beads [#5898](https://github.com/gastownhall/beads/issues/5898) (66), BDP protocol [#6051](https://github.com/gastownhall/beads/issues/6051) (19), full-text search including comments [#2883](https://github.com/gastownhall/beads/issues/2883) (8).

**Themes.**
1. **Weight and install/migration pain** (#2573, #1856, #2938, #1835, #1812, #1516, #1752): the Dolt move is the single most-upvoted grievance; maintainers did not reverse it (SQLite request closed not-planned; SQLite fully removed in 1.3.0). Data-loss bugs continue to surface (e.g. [#6301](https://github.com/gastownhall/beads/issues/6301), `bd gc/prune` deleted 48 open issues, P0, fixed 11-04).
2. **Docs and approachability** (#376, #2938, #1335, #976).
3. **Agent-tool integration breadth** (#1321, #3145, #3924, #5161, #5655, #1361): people want a correct, idempotent hook/skill for *their* agent.
4. **Memory as a first-class object** (#5877, #7656, #5169, #3539) — the biggest design effort in the repo right now.
5. **Release cadence / version pinning** (#4469, #4848, #3006, discussion #4434).
6. **Human-side ergonomics** (#408 kanban, #3284 `$EDITOR`, #4051 attachments, #2883 search in comments).

## Ideas worth stealing for `ticket` (ranked 1–10; each: what + why for a local-first single-binary tracker with embedded web UI; mark [trivial|moderate|hard] effort)

1. **Compaction-recovering session prime (`bd prime` pattern)** — a `ticket prime` (or `/ticket` slash) that prints ~1–2k tokens: open tasks, ready work, unanswered questions, project conventions, and re-fires on SessionStart/after-compaction via a documented hook JSON. `ticket` already has the data (SQLite + mirror); this makes it the agent's memory *without* any agent-specific code paths. Cheapest, highest-leverage steal. [trivial]
2. **Agent-driven semantic compaction with an analyze/apply split** — `ticket compact --analyze --json` exports candidates (old closed tasks), the agent (or web UI) authors summaries, `--apply` folds them in. No API key in the core binary; keeps the markdown mirror lean; matches `ticket`'s "keep disk lean" ethos and its existing compaction-adjacent needs. [moderate]
3. **Persistent memories injected at prime time (`bd remember/recall/memories`)** — a small `memories` table (key, content) that `ticket prime` appends; explicitly positions `ticket` against MEMORY.md sprawl. Tiny schema addition (append-only migration), huge agent-UX win. [moderate]
4. **Ready-work as a first-class, explainable query** — `bd ready` semantics: open + all blocking deps closed + not claimed/deferred, with `--explain` giving per-issue reasoning ("blocked by TCK-12 (open)"). If `ticket` has deps, exposing this in CLI *and* the web UI's default view is the single most agent-useful view. [moderate]
5. **`discovered-from` dependency type** — a typed edge meaning "found while working on X". One row in a dep-types enum; agents create these constantly and they capture provenance nothing else does. [trivial]
6. **Policy profiles for agent git authority** — `conservative | minimal | team-maintainer` printed into primed context and stored per project; hard per-branch constraints override. Gives humans a single, auditable knob for "may the agent commit/push?" — pairs perfectly with `ticket`'s question-inbox (conservative default = ask before irreversible ops). [trivial]
7. **Orphan detection via commit-message convention** — encourage `(TCK-NNNN)` in commit messages (the CLI tree/docs are frozen, so this is docs+an optional `ticket doctor` check): cross-reference git log against open tasks to find work committed but never closed. Purely read-only analysis. [moderate]
8. **Human-approval gates** — a task type whose unblocking condition is "a human resolved this" (plus cheap timer/external conditions later). Generalizes `ticket`'s question-inbox into the dependency graph: blocked tasks stay in `ready`'s shadow until a human answers in the web UI. [moderate]
9. **Versioned JSON envelope with truncation info** — `{"schema_version":1,"data":...}` + `pagination:{returned,total,truncated}` on list commands, with a documented additive-change policy. `ticket --json` is a frozen contract already; adding an envelope is a contract change but future-proofs every agent consumer. [trivial]
10. **Ephemeral tasks excluded from the mirror ("wisps")** — a `--ephemeral` flag for scratch/operational tasks (patrol loops, one-off checklists) that live in SQLite but never render to `docs/tasks/`, with bulk GC. Solves mirror noise without a second tracker. [moderate]

(Honorable mentions, not ranked: adaptive hash IDs to make multi-clone/branch workflows merge-safe — a real architecture fork for `ticket`'s sequential TCK IDs, only worth it if multi-agent-on-many-clones becomes a core scenario; managed-section markers with version+hash for the `AGENTS.md` skill block so `--check/--remove` can detect stale installs.)

### Implications for `ticket` — delta since Aug 2026

1. **Beads has left the lightweight, solo, local-first niche.** Dolt-only, proxied servers, an HTTP API, leases, federation protocol work and a commercial Team Server all point at teams and agent fleets; Thoughtworks calls it "heavier". The most-upvoted issue in the repo (#2573, 37 👍) and the closed-not-planned SQLite request (#1835) are the users `ticket` is built for: a single binary, SQLite, a markdown mirror and a web UI. Say so in positioning. Keep ticket's migrations append-only, reversible by backup, and never one-way without telling the user. Beads' 1.4.0 one-way schema jump and its stream of data-loss fixes (#6301, the v1.3.2 purge/backup bugs) are the anti-pattern.
2. **Steal `--brief` for list/ready output (new, ranked ≈ #2).** Beads measured 93% smaller `ready --json` by leaving out free-form text, and 89% smaller with dep projection. `ticket`'s markdown/JSON outputs are frozen contracts, so add it as an opt-in flag with a golden-file and `MD_FMT_VERSION` bump. Do better than Beads by marking omitted fields in the output (their known caveat: you can't tell an omitted field from an empty one). [trivial–moderate]
3. **Leases plus a distinct exit code for compare-and-set conflicts.** Any "claim" in `ticket` should expire (a TTL with heartbeat/reclaim), and a lost race should get a dedicated exit code so agents can skip cleanly. The current contract is 0/1/2, so this means adding a code. Beads users already want the TTL configurable (#5681). [moderate]
   - Also watch: Memory Beads (#5877) is moving memories from a key/value table onto the graph with links and provenance. Steal idea #3 (memories) should stay a small table for now and revisit once their design settles. Users push back on the hard "no MEMORY.md" rule (#5169), so make ticket's version advisory. Human-side asks that Beads won't do (kanban #408, `$EDITOR` editing, attachments, searching comments) are areas where ticket's web UI is already ahead.

## Sources (URLs + local cloned file paths you verified)

**Refresh 2026-11-14 sources**
- GitHub API: `gh api repos/gastownhall/beads` (stars/forks/open count), `gh release list`, `gh release view v1.3.0|v1.3.1|v1.3.2|v1.3.3|v1.3.4|v1.4.0-rc.2`, `gh api repos/gastownhall/beads/commits?since=2026-08-28`, `gh api search/issues` (reactions/comments sorts; open issues 1,073, open PRs 724), GraphQL discussions (144 total)
- Releases: https://github.com/gastownhall/beads/releases/tag/v1.3.0 · https://github.com/gastownhall/beads/releases/tag/v1.3.4 · https://github.com/gastownhall/beads/releases/tag/v1.4.0-rc.2
- Thoughtworks Radar (Nov 2026, Trial): https://www.thoughtworks.com/en-au/radar/tools/beads · Gas City / Beads Team Server: https://gascity.com/ · BDP draft: https://github.com/gastownhall/bdp
- Local clone `/Users/boyd/wip/ticket/research/beads` at `8cdfa79` (2026-11-13): `CHANGELOG.md` (16,341 lines; Unreleased lines 8–5707), `README.md` ("Storage Modes", "HTTP Backend (experimental)"), `go.mod` (Dolt pin, Go 1.27.3/toolchain 1.27.4), `cmd/bd/{serve,connect,sync,heartbeat,reclaim,versions,upgrade,edit}.go`

**URLs**
- Repo: https://github.com/gastownhall/beads (GitHub API stats fetched 2026-08-28: 26,668 stars; v1.2.2; pushed 2026-08-28)
- Docs site: https://beads.gascity.com/ · Yegge's announcement: https://steve-yegge.medium.com/introducing-beads-a-coding-agent-memory-system-637d7d92514a (fetched via reader; content verified) · https://steve-yegge.medium.com/beads-for-blobfish-80c7a2977ffa · https://steve-yegge.medium.com/beads-best-practices-2db636b9760c · https://steve-yegge.medium.com/beads-blows-up-a0a61bb889b4
- HN thread (critique quotes fetched via Algolia API): https://news.ycombinator.com/item?id=46075616 (111 pts, 68 comments, 2025-11-28)
- Community reviews: https://www.reddit.com/r/ClaudeCode/comments/1ov1z94/ (3-week review) · r/ClaudeCode "Am I an idiot for using Beads rather than PROJECT.md?" (git-workflow critique)
- Rust/SQLite port (community sentiment): https://github.com/Dicklesworthstone/beads_rust
- MCP distribution: https://www.pypi.org/project/beads-mcp/ · npm: https://www.npmjs.com/package/@beads/bd

**Local cloned files** (repo at /Users/boyd/wip/ticket/research/beads, commit `71377f2` 2026-08-27)
- `README.md` (storage modes, features, quick start, ID hierarchy, sync) · `LICENSE` (MIT) · `CHANGELOG.md` (activity/volume) · `AGENTS.md` + `AGENT_INSTRUCTIONS.md` (dogfooding, commit convention, design system) · `issues.jsonl` (export sample)
- `docs/core-concepts/issues.md`, `dependencies.md`, `hash-ids.md`, `adaptive-ids.md`, `graph-links.md`, `sync-concepts.md`, `labels.md`/`metadata.md` (tree verified)
- `docs/getting-started/ide-setup.md` (recipes, template/policy profiles, managed sections, Claude/Gemini hooks) · `quickstart.md` (`.beads/` creation) · `installation.md` (tree verified)
- `docs/architecture/dolt.md` (modes, Dolt 2.2.0 pin + 2.3.x regression, migration, maintenance)
- `docs/multi-agent/coordination.md`, `federation.md` (claim/handoff/merge slots; sovereignty tiers) · `docs/workflows/molecules.md`, `wisps.md`, `gates.md` (tree verified)
- `docs/cli-reference/`: `prime.md`, `ready.md`, `remember.md`, `memories.md`, `compact.md`, `admin.md` (semantic compaction), `hooks.md`, `human.md`, `swarm.md`, `github.md`, `mail.md`, `find-duplicates.md`, `statuses.md`, `init.md`
- `docs/reference/faq.md` (positioning, IDs, modes, sync) · `docs/reference/json-schema.md` (envelope contract) · `docs/reference/configuration.md` (config precedence)
- `internal/types/types.go` (issue-type constants, lines 710–728) · `internal/ui/pager.go` (terminal UX) · `cmd/bd/` command listing (70+ commands) · `.beads/`, `.claude/` (dogfood layout)
