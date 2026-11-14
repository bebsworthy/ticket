# Linear — research report

- **Status line**: https://linear.app · proprietary SaaS (closed source; not self-hostable) · stack (as known): Elixir/Phoenix backend with PostgreSQL and a GraphQL API; React client built on a custom local-first sync engine (client-side DB + persisted transaction queue + realtime sync protocol; details from CTO Tuomas Artman's talks and reverse-engineering write-ups) · adoption: homepage claims "Linear powers over 40,000 product teams", named customers include OpenAI, Ramp, Opendoor (https://linear.app/). Positioned in 2026 as "the product development system for teams and agents… designed for the AI era". *(Refresh 2026-11-14: the 40,000 figure was not re-checked; by Nov 2026 Linear also ships its own code-review surface (Diffs/Reviews) and a cloud coding agent, so it now competes with GitHub's PR UI as well as with issue trackers.)*

## What it is

Linear is an opinionated issue tracker and product-planning system for software teams: issues organized in teams, time-boxed cycles, projects with milestones, and initiatives that group projects under company objectives. Its differentiation is (a) extreme speed and polish — the whole UI reads from a local replica and syncs in real time, so every interaction is instant; (b) keyboard-first operation with a strict, learnable keymap; and (c) a tightly scoped data model that deliberately refuses options (fixed 5 priorities, no hour estimates, category-locked statuses). Since 2025 it has repositioned around human+agent collaboration: built-in Linear Agent, an MCP server, and a third-party Agent API where external agents (coding agents, ChatPRD, etc.) exist as first-class workspace users. Surfaces: web, macOS/Windows desktop apps, iOS/Android mobile. Since mid-2026 it also covers the code side of the loop: **Diffs** (native PR review synced to GitHub, May 2026), **coding sessions** (Linear's cloud coding agent, June 2026), and **Loops** (scheduled or event-triggered agent automations). See the refresh section below.

## Data model & core concepts

Hierarchy: **Workspace → Initiative → Project → (Parent) Issue → Sub-issues**, with **Teams** owning issues, workflows, cycles, triage, labels and estimate settings.

- **Issues** — the fundamental unit of work (https://linear.app/docs). An issue belongs to exactly one team and gets a per-team identifier + number (`TEAM-123`); title+status required, everything else optional (https://linear.app/docs/creating-issues).
- **Sub-issues** — any issue can take a parent; nesting depth is unbounded. Children inherit team, priority, project (not labels; assignee conditionally). Per-team automation: parent auto-closes when all sub-issues complete, and completing a parent auto-closes remaining sub-issues. Bulk creation by pasting a list of titles or converting checklist selections (https://linear.app/docs/parent-and-sub-issues).
- **Projects** — "units of work that have a clear outcome or planned completion date"; span multiple teams; single **lead** field ("to keep ownership of the project clear"), milestones, project updates, progress graphs. Date precision is intentionally fuzzy: start/target dates can be a year, half-year, quarter, month, or day. An issue can belong to only one project at a time (https://linear.app/docs/projects). *Refresh (Sep 2026):* projects can have a **lead team**; teams can own project labels/statuses (Business+); projects and initiatives got **durable, human-legible IDs** "for referencing work reliably in agent workflows and external tools" (format not documented in the changelog) (https://linear.app/changelog/2026-09-24-new-controls-for-linear-coding-agent).
- **Initiatives** — group projects under a shared objective; per-initiative **health** derived from the latest update (on track / at risk / off track) and rollup of active-project updates; target date; Business/Enterprise features (https://linear.app/docs/initiatives). Since Aug 13 2026 teams can **lead** initiatives, and initiatives led by private teams are visible only to that team (https://linear.app/changelog/2026-08-13-team-initiatives; missed in the original report). Former "roadmaps" were renamed to Initiatives.
- **Cycles** — team-scoped, 1–8 week repeating time-boxes (auto-created up to 15 ahead), with automatic rollover of open issues, optional cooldown breaks, scope/effort charts, and a **capacity dial** predicting completion likelihood from the last three cycles' velocity. Cycles are explicitly "not tied to releases" (https://linear.app/docs/use-cycles).
- **Triage** — an optional team-level inbox that catches issues created by integrations or by members outside the team. Reviewer actions: accept (`1`), mark duplicate (`2`), decline (`3`), snooze (`H`). **Triage responsibility** can auto-assign on-call reviewers from PagerDuty/OpsGenie/Rootly/Incident.io schedules; **Triage Rules** auto-set assignee/status/priority/etc.; **Triage Intelligence** (LLM) suggests assignees, labels, and duplicate flags (https://linear.app/docs/triage).
- **Workflow states** — default flow `Backlog > Todo > In Progress > Done > Canceled`; custom statuses per team but grouped into **fixed-order categories** (Backlog, Unstarted, Started, Completed, Canceled) plus a reserved, non-customizable **Duplicate** status and an optional Triage category. Auto-close inactive issues; auto-archive is automatic-only, never manual (https://linear.app/docs/configuring-workflows).
- **Priorities** — exactly five levels (No priority / Low / Medium / High / Urgent); no custom priorities because "too many options reduce usefulness". Urgent notifies the assignee. In priority-ordered views, drag-to-rank persists **globally** for the whole workspace (https://linear.app/docs/priority).
- **Labels** — workspace- and team-scoped, colored, organized into label groups (max 250 labels per group) (https://linear.app/docs/labels). *Refresh:* label groups can be **multi-select** since Oct 2026 (previously one label per group), and label names **can no longer contain emoji** since Sep 2026 (https://linear.app/changelog/2026-10-22-slack-and-github-loops, https://linear.app/changelog/2026-09-03-priority-inbox).
- **Estimates** — four scales to pick per team: Exponential (1,2,4,8,16…), Fibonacci (1,2,3,5,8…), Linear (1..5…), T-Shirt (XS–XL…); no hours. Unestimated issues count as 1 point by default; T-shirt sizes convert to Fibonacci for graphs; estimates drive cycle/project effort analytics (https://linear.app/docs/estimates).
- **Relations** — `Related` (auto-created when an issue is referenced in a description/comment), `Blocked by` (`M B`), `Blocks` (`M X`), and `Duplicate` (moves the issue to the reserved Duplicate status, one-directional, with banner + sidebar link to the canonical issue). When a blocker resolves, the relation **demotes to Related** automatically (https://linear.app/docs/issue-relations).
- **Emoji identifiers** — emoji can be set as icons for teams, projects, and custom views ("some of our customers are heavy emoji users"); icon/emoji search in pickers (https://linear.app/changelog/page/13, https://linear.app/changelog/page/8).
- **Other entities** — documents, customer requests, dashboards, project/initiative updates; nearly any object can be favorited (https://linear.app/docs/favorites).

## Human UX — features & delight (be concrete: name the interactions)

**Keyboard-first operation** (composite from https://keycombiner.com/collections/linear/, https://linear.app/docs/inbox, https://linear.app/docs/triage, https://linear.app/docs/editor, https://linear.app/docs/select-issues):

- `Cmd+K` command menu — the universal control: navigate, run commands, change any property, find "Undo". Fuzzy-matched since Sep 2026; exact command matches rank above same-titled issues since Nov 2026. `Cmd/Ctrl+N` opens a creation menu that depends on the current view (https://linear.app/changelog/2026-09-03-priority-inbox, https://linear.app/changelog/2026-11-12-bring-your-own-key). `/` opens quick search; `?` opens a searchable keyboard-shortcut help sheet.
- **Chord grammar (two-step prefixes)**: `G`-then-key navigates (`G I` inbox, `G M` my issues, `G A` active, `G B` backlog, `G D` board, `G C` cycles, `G P` projects, `G S` settings, `G T` triage); `O`-then-key opens a favorite/project/cycle/user/team (`O F`, `O T`…); `M`-then-key sets relations (`M B` blocked-by, `M X` blocks, `M R` related).
- Single-letter issue actions: `C` new issue, `V` fullscreen creation, `E` edit, `R` rename, `A` assign, `I` assign to me, `L`/`Shift+L` add/remove label, `S` status, `P` priority, `Shift+E` estimate, `Cmd+D` due date, `Shift+C` add to cycle, `Shift+P` add to project, `Cmd+Shift+O` create sub-issue, `X` select in list, `#` archive, `Cmd+.` copy ID/URL.
- List ergonomics: `J/K`/arrows move, `Space` peeks into an issue (hover + hold preview), `Enter`/`O` opens, `Shift+Click` multi-select, `Alt+U` mark all inbox read, number keys `1/2/3` accept/duplicate/decline in triage, `Alt+F` favorite the focused item, `F` filter (with `Shift+F` clear last filter, `Alt+Shift+F` clear all).

**Undo** — "you can now undo almost every operation that changes issues, notifications, cycles or projects" via `Cmd+Z` or the command menu, including **batch** operations; after undoing, Linear takes you back to the page where the operation happened and re-selects the affected issues (https://linear.app/changelog/undo-actions).

**Inbox & reminders** — notification center for subscribed issues (auto-subscribe on create/assign/mention) with `H` snooze, per-object reminders ("Remind me about this issue…", natural-language dates like "next quarter"), read/unread toggles, quick-search filtering, and a 2,000-open-notification cap (https://linear.app/docs/inbox). *Refresh (Sep 2026):* a **Priority** inbox tab separates what needs attention from what can wait. Linear chooses the default selection with criteria it doesn't document; users can change it by notification source or filter (https://linear.app/changelog/2026-09-03-priority-inbox).

**My Issues** — a curated cross-team page with four tabs (assigned / created / subscribed / recent activity); assigned issues use a "focus order": urgent → SLA → blockers → cycle work → other active → triage → backlog → completed (https://linear.app/docs/my-issues).

**Favorites & sidebar** — star issues, projects, views, documents, initiatives, cycles, labels, teams, customers, dashboards, PRs, releases; favorites support folders and drag ordering; a team's views nest under the team in the sidebar (https://linear.app/docs/favorites).

**Custom views & board** — any filter/grouping/display combination can be saved as a named view (personal or shared); list/board/timeline layouts; drag-drop between board columns; in priority-ordered views drag order is global. Display options control grouping, sub-issue visibility, and completed-issue hiding (https://linear.app/docs/projects, https://linear.app/docs/parent-and-sub-issues).

**Creation ergonomics** — drafts autosave locally per client, explicitly saved drafts sync and persist 6 months; creation supports templates, URL pre-fill (`linear.new?priority=Urgent&assignee=me`), email-to-issue with attachments, and sub-issue bulk creation by pasting titles (https://linear.app/docs/creating-issues, https://linear.app/docs/parent-and-sub-issues).

**Look & feel** — dark/light themes with presets and fully custom themes (community gallery at linear.style), system-follow option; 2024 UI overhaul raised contrast and kept a "Magic Blue" retro theme (https://linear.app/docs/account-preferences, https://linear.app/changelog/2020-12-04-themes, https://linear.app/changelog/2024-03-20-new-linear-ui). Desktop apps for macOS/Windows, mobile for iOS/Android "away from keyboard" workflows (https://linear.app/download).

**Why people call it the fastest/most delightful tracker**: every mutation is applied to a local replica first (optimistic UI) and synced over a realtime protocol — no spinners, instant navigation, offline-tolerant use — plus the disciplined keymap means common flows never touch the mouse. Engineering background: "Scaling the Linear Sync Engine" (Tuomas Artman) at https://linear.app/now/scaling-the-linear-sync-engine; third-party deep dives at https://marknotfound.com/posts/reverse-engineering-linears-sync-magic/ and the HN discussion of that talk.

## Agent / AI integration

- **Linear Agent** (built-in, on by default): a conversational assistant grounded in workspace context. Entry points: dedicated agent chat (`Cmd/Ctrl+J`), `@Linear` mentions in comments/descriptions, and Slack. Capabilities: create/update issues, projects, milestones, initiatives; summarize; draft documents/updates; plan cycles; **coding sessions** that read the codebase and stream reviewable diffs in a cloud sandbox; **Skills** (saved workflows invoked via slash commands, personal or team-shared); **Loops** (background automations on a schedule or event, e.g. triage/follow-ups, each run inheriting prior run history). Behavior steered by workspace/team/personal "Guidance" instructions. Operates within the acting user's permissions (https://linear.app/docs/linear-agent, https://linear.app/ai).
- **MCP server**: centrally hosted Streamable HTTP at `https://mcp.linear.app/mcp` (read-only sibling endpoint `/mcp/readonly`; legacy SSE deprecated per Feb 2026 changelog — *as of Nov 2026 the docs still list `/sse` as a deprecated fallback, so it has not been removed yet*). Auth: OAuth 2.1 with dynamic client registration, or bearer API keys; scope-based read-only (a `read`-scoped token "can't reach write APIs"). Tools cover finding/creating/updating issues, projects, comments, and (per Nov 2026 docs) documents; Feb 2026 added initiative create/edit + initiative updates, project milestones + project updates, project labels, image loading, URL-based resource loading, and cut token consumption via better tool docs (https://linear.app/docs/mcp, https://linear.app/changelog/2026-02-05-linear-mcp-for-product-management, https://linear.app/changelog/2025-05-01-mcp).
- **Agent API for third parties** (developer preview): agents are installed like OAuth apps and behave as workspace "app users" — mentionable (`app:mentionable`) and assignable (`app:assignable`). Delegating an issue makes the agent the **delegate**, not the assignee — the human "remains the primary assignee and owner". An `AgentSessionEvent` webhook opens an **agent session**; the agent emits user-visible **activities** (recommended: a `thought` activity within 10 seconds); session state derives from those activities. Agents are not billable seats; admins control team access and get `PermissionChange` webhooks. Agents cannot be project members or leads. *Unverified:* the Nov 2026 developer page no longer shows a "developer preview" label in the parts I fetched, and I couldn't confirm whether the API is now GA (https://linear.app/developers/agents, https://linear.app/docs/agents-in-linear, https://linear.app/changelog/2025-05-20-linear-for-agents).
- **Intake & triage automation**: Linear **Asks** turns Slack/email/web-form requests into issues with AI duplicate detection, rule-based auto-assignment, SLAs, and bidirectional comment sync back to the request channel (https://linear.app/asks). **Triage Intelligence** suggests assignees/teams/labels/related issues; triage rules apply deterministic routing; "every agent action leaves a record in Linear" (https://linear.app/ai, https://linear.app/docs/triage).

## Ops & architecture notes

- **Local-first sync engine**: the client keeps a full local replica (SQLite on desktop; IndexedDB-backed stores on web per community analyses) plus a persisted operation/transaction queue; a realtime sync protocol ships incremental packets; the app remains usable offline and replays mutations on reconnect. Backend: Elixir/Phoenix, PostgreSQL, GraphQL public API + webhooks (https://linear.app/now/scaling-the-linear-sync-engine, https://marknotfound.com/posts/reverse-engineering-linears-sync-magic/).
- **GraphQL API + webhooks** power 250+ third-party integrations (https://linear.app/docs/integration-directory).
- **MCP is centrally hosted**, multi-tenant, with OAuth 2.1 + dynamic client registration; enterprise adds Okta-managed auth; per-workspace auth contexts (https://linear.app/docs/mcp).
- **Release discipline**: a public changelog ships in small increments (themes, undo, shortcuts-help, nested sub-issues display, team retirement all landed as changelog entries) — itself a "build in public" practice from the Linear Method (https://linear.app/method).
- **Opinionated defaults as architecture**: fixed priority enum, fixed status categories, single-project membership, no hour estimates — the schema enforces the method (docs cited above).

**Linear Method philosophy worth borrowing** (https://linear.app/method): clear product direction; goals that are actually useful; prioritize enablers and blockers; keep project scope deliberately small; generate and maintain momentum; **use issues instead of user stories**; launch often (launches as ongoing, not one-off); build in public / work transparently; a general stance of fewer options and strong opinions over configurability.

## Ideas worth stealing for `ticket` (ranked 1–12; each item: what + why it matters for a local-first single-binary tracker with embedded web UI; mark each as [trivial|moderate|hard] effort)

1. **`?` searchable keyboard-shortcut sheet in the SPA** — [trivial]. A static keymap component with filter. Zero schema impact, instantly signals "this tool is fast and serious"; Linear's is just a redesigned searchable overlay (https://linear.app/changelog/2021-03-25-keyboard-shortcuts-help).
2. **Command palette (`Cmd+K`) with inline property setting** — [moderate]. One component federating: navigation, command execution, and `status=`, `priority=`, `assignee=`-style property mutations against the local API. Because ticket's SPA talks to a local axum server, every palette action can be synchronous-fast — Linear's signature delight is reproducible without any sync engine.
3. **Global undo backed by an operation log** — [moderate]. Add an append-only op table in SQLite (op type, payload, inverse) surfaced as `Cmd+Z`/`Shift+Cmd+Z` in the SPA and `ticket undo` on the CLI. Linear undoes batch ops and navigates you back to the affected object — huge safety net for a tool whose mutations also rewrite a markdown mirror.
4. **Emoji icons for tasks, projects, and views** — [trivial]. One nullable column + a picker; renders for free in the markdown mirror (emoji are plain text). Linear added this purely because users scan by icon; it makes list views readable at a glance without new UI chrome.
5. **Blocks / blocked-by relations that auto-demote to `related`** — [moderate]. ticket has relations in its model concept space; adding `blocks`/`blocked-by` with a resolver hook that demotes resolved blockers to `related` (and surfacing "blocked" flags in list views) gives dependency awareness without Gantt machinery. Linear's trick — the relationship *changes state itself* — is what makes dependencies low-maintenance.
6. **Named, favoriteable saved views (filter + grouping + display)** — [moderate]. Persist view definitions (JSON) as first-class objects, list them in the sidebar, allow pinning. Mirrors ticket's file-based nature well: a saved view could serialize cleanly into the markdown mirror for git-friendliness and sharing.
7. **Sub-issue status rollup automation** — [moderate]. When all children reach a done state, offer/auto-apply parent completion (and optionally the inverse), with a per-project opt-out. Pure store-layer logic plus a confirmation toast; makes ticket's hierarchy self-maintaining instead of bookkeeping.
8. **Snooze + reminders on any task** — [moderate]. `H` to snooze a task (hidden until a time or new activity), plus "remind me" with natural-language dates. On rebuild (`ticket serve` up), surface snoozed/reminder items at top of a small inbox-like list. Cheap to implement locally — no server scheduler needed if evaluation happens at open/serve time.
9. **Local MCP server over the same mutation layer as the CLI** — [moderate]. Linear's biggest 2025–26 bet: agents are users. ticket is already single-binary and local; exposing an stdio MCP server whose tools (`find_tasks`, `create_task`, `update_task`, `comment`) call the exact same store APIs as the CLI (never raw SQL, per repo rules) makes Claude/agents first-class ticket users with near-zero infra.
10. **Curated "My Tasks" focus ordering** — [moderate]. One cross-project view ranking: urgent → blocked-by-open → in-progress → active → backlog → done, with sections hidden when empty. Linear proves a single ranked list beats manual triage for personal work; all inputs (priority, relations, status) already exist in ticket's model.
11. **Triage inbox for externally-created tasks** — [moderate]. A per-project holding state for tasks created by tools/other people, with accept/duplicate/decline/snooze keys and optional "triage responsibility" rotation. Keeps integration noise out of the working list; maps naturally onto ticket's project-scoped store.
12. **Draft autosave during task creation** — [trivial]. Persist the partially-filled create form to localStorage (or a drafts table) on every keystroke; restore on reopen. Linear's local drafts survive crashes; a small touch that makes the SPA feel trustworthy.

## Changes since Aug 2026 (refreshed 2026-11-14)

Source: the headline changelog posts from 2026-09-03 to 2026-11-12, each read in full, plus the current MCP and Agent API docs. A few relevant pre-cutoff items that the original report missed are flagged.

**Missed before the cutoff (context):** **Diffs**, Linear's native PR review that syncs back to GitHub, launched 2026-05-27 (https://linear.app/changelog/2026-05-27-linear-diffs). **Coding sessions**, a cloud-sandboxed coding agent, launched 2026-06-11 (https://linear.app/changelog/2026-06-11-coding-sessions). On 2026-08-20 coding sessions added per-repo environments, browser testing with before/after screenshots, and new pricing: model tokens at provider rates plus $0.25 per 20-minute sandbox block (https://linear.app/changelog/2026-08-20-coding-environments). On 2026-08-13 teams could lead initiatives, and Enterprise got Okta-managed MCP auth (https://linear.app/changelog/2026-08-13-team-initiatives).

**Agent / AI**
- **Loops grew into a general automation engine.** Sep 14: Loops can trigger on project, initiative, cycle and issue field changes, edit documents, and post to Slack. Each run is a conversation with Linear Agent that you can continue. Sep 24: team-membership triggers, plus running a loop on a multi-selection from `Cmd+K`. Oct 22: **Slack and GitHub event triggers**, shareable loop templates, and per-loop reasoning levels (Auto/Low/Medium/High). Sep 3: hourly schedules, and owners are notified if someone else disables their loop (https://linear.app/changelog/2026-09-14-loops-for-product-management, https://linear.app/changelog/2026-09-24-new-controls-for-linear-coding-agent, https://linear.app/changelog/2026-10-22-slack-and-github-loops, https://linear.app/changelog/2026-09-03-priority-inbox).
- **Coding agent controls.** Sep 24: adaptive routing sends simple tasks to a faster model; environment secrets; open-weight models (GLM first). Oct 8: diffs stream live during a session, including uncommitted changes. Nov 12: **BYOK**, where admins plug in OpenAI, Anthropic, Bedrock, Azure, OpenRouter or Vercel keys; the provider bills tokens and Linear still bills sandbox time (https://linear.app/changelog/2026-11-12-bring-your-own-key).
- **Agent sessions (third-party agents).** Mentioning a third-party agent now sends a follow-up to its most recent session on that issue, whether that session is still running or finished (Sep 24). Agent status badges were fixed on unassigned delegated issues that need attention (Oct 8). Files can be attached to agent session messages, and failed sandbox starts show an error instead of looking busy (Nov 12).
- **Governance.** Admins can approve third-party apps and agents before they're installed (Sep 3). An AI-credit usage explorer breaks spend down by team, user, feature or loop, with hard **spend limits** at workspace, user and loop level (Oct 8). OAuth now requires S256 PKCE, token endpoints are rate-limited, and client-credentials tokens no longer leak access to public teams (Oct 8 to Nov 12).
- **Linear Agent.** Drafts projects with the agent before they go live (Sep 3). Can contact support for you (Sep 24). Gained a Figma MCP connector (Oct 22). Can be stopped mid-request in a comment thread; skills show their description and creator on hover (Nov 12).
- **MCP.** `list_teams`/`get_team` now expose visibility and `retiredAt` (Sep 14). New `list_customer_needs` tool (Oct 8). Sub-issues created via MCP inherit the parent's project (Oct 22). Many of these closed GitHub asks shipped within days, e.g. linear/linear#1260 to Sep 14. `/sse` is still live but deprecated (https://linear.app/docs/mcp).
- **Code review.** Stacked PRs (Oct 8), Guided Reviews on Basic, rich image/PDF/Markdown previews in diffs (Sep 3), a "Resolve conflicts" button that opens agent chat (Oct 22), and Diffs on iOS/Android (Nov 5, https://linear.app/changelog/2026-11-04-mobile-diffs).

**Human UX**
- **Priority inbox** tab (Sep 3). "Delete all completed" also clears handled review requests (Oct 22).
- **Keyboard and command menu.** Fuzzy `Cmd+K`; `Cmd/Ctrl+N` view-aware creation menu; `O G` opens linked PRs (Sep 3). `Alt+click` replaces a filter selection (Sep 24). A keyboard shortcut dismisses toasts (Oct 8). Accessibility work: Tab reaches the document TOC, and `Alt+F10` focuses the block toolbar (Nov 12).
- **Editor and docs.** `/callout` blocks (Sep 14). `[[` finds or creates documents inline (Oct 8). Pasting TSV creates tables (Sep 24). Comments on links (Sep 14).
- **Views and filters.** "No labels" and "My teams" filters; loops can be favorited, and favorites folders can copy every item's URL (Sep 3). Nested sub-issues now show only the ones matching the filter (Sep 24). Lead-team filters (Sep 24, Oct 22). Issues can be saved as drafts (Oct 8).
- **Projects and initiatives.** Lead teams, team-owned project labels/statuses, and durable IDs (Sep 24). Agent-set fuzzy target dates (month/quarter/half/year) on initiatives (Nov 12).
- **Admin.** CSV exports and bulk member actions (Sep 3). Webhook quotas of 30 per team and 50 per workspace (Oct 8).

**What did *not* change** (as far as the changelog shows): no custom fields, no time tracking, no self-hosting or offline-first export, and still no official CLI (an open ask, below). Linear is still a cloud-only SaaS.

## Most-requested features / user asks

**How strong the evidence is: weak to moderate.** Linear has no public issue tracker or public voting board. The GitHub repo `linear/linear` (SDK and API issues, 1.7k stars) is the only public venue with reaction counts, and its numbers are small (the top issue has 44 👍). It skews toward API and MCP developers. HN gave almost nothing: Linear's own posts since Aug 2026 got ≤5 points and no comments (hn.algolia.com search). Reddit could not be fetched by my tools, and review and comparison sites are mostly vendor-affiliated. So treat the list below as the *developer/agent-builder* voice, not the general user base.

| # | Ask | Signal | Source |
|---|-----|--------|--------|
| 1 | Auto-apply a label to every issue in a project | 44 👍, 16 comments; open since 2024-05 (the all-time top issue) | https://github.com/linear/linear/issues/529 |
| 2 | **Bulk/batch issue creation via MCP** (`issueBatchCreate`) | 9 reactions, 5 comments; open. An older batch-create mutation ask (#210) had 7 👍 | https://github.com/linear/linear/issues/1087, https://github.com/linear/linear/issues/210 |
| 3 | Expose manual `sortOrder` (backlog rank) to MCP read and write | 3 👍, 5 comments; open | https://github.com/linear/linear/issues/1113 |
| 4 | MCP parity with the GraphQL API: favorites, label retire/restore, label descriptions, project labels, archived flags, delegate fields, reminders, Loops | Many 0–2-reaction issues. Steady stream; most closed quickly (Sep 2026) | https://github.com/linear/linear/issues/1331, /1248, /1245, /1246, /1247, /1292, /1033, /1228 |
| 5 | MCP safety hints: mark create-only tools `destructiveHint: false` (all `save_*` tools are flagged destructive, so clients over-prompt) | 1 comment; open (Nov 2026) | https://github.com/linear/linear/issues/1327 |
| 6 | **Official CLI** with `auth login`, keychain token storage, and expiring personal API keys | open (2026-11-12), no reactions yet | https://github.com/linear/linear/issues/1335 |
| 7 | Mixed hierarchy views (initiatives + projects + issues in one custom view); sub-issues visually tied to parent on boards | open, low reactions | https://github.com/linear/linear/issues/1281, /1192, /1193 |
| 8 | GitHub/PR workflow glue: auto-assign reviewer, release version tags, delete branch after merge | 24 👍 (#294), 18 👍 (#325), both closed; #1241 open | https://github.com/linear/linear/issues/294, /325, /1241 |
| 9 | Custom fields / issue types; time tracking | #440 (7 reactions, closed). Review sites repeatedly name custom fields as the top limitation (vendor-affiliated sources, so this one is weak) | https://github.com/linear/linear/issues/440, https://www.g2.com/products/linear, https://toolradar.com/tools/linear |

The recurring theme since Aug 2026 is **agent builders asking for MCP to match the full API**: batch writes, ordering, accurate destructive hints, and archived/retired metadata. Linear closes these quickly, which shows it treats MCP as a first-class surface.

## Implications for ticket (delta, Nov 2026)

1. **The agent loop is now the product, and it runs on events, not polls.** Loops triggered by field changes, Slack and GitHub, plus a "continue this run" conversation, make Linear's tracker a scheduler for agents. ticket's question loop is the human-in-the-loop half. The cheap local equivalent is hooks/triggers on store mutations (status change, question answered) that run a configured command. That needs no cloud scheduler, only the same mutation layer the CLI uses.
2. **MCP/CLI parity and safety metadata are what agent builders ask for most.** The top recent asks are batch create, rank/sortOrder access, accurate `destructiveHint`s, archived flags, and an official CLI with token hygiene. ticket already has a CLI as its frozen contract. It should guarantee every CLI verb has a batch form (stdin JSONL already fits), expose manual rank, and, if it adds MCP, annotate read/create/destructive tools honestly. This is a cheap way to beat Linear.
3. **Stable, human-legible IDs for every object are table stakes.** Linear added durable IDs to projects and initiatives specifically "for agent workflows". ticket's hash IDs (TCK-xxxx) already do this for tasks. Extend the same scheme to any container ticket adds (projects/epics, saved views) so agents and the markdown mirror never key off names. A smaller point: Linear's **Priority inbox** (attention vs. FYI) is a clean model for surfacing unanswered agent questions over routine activity in ticket's SPA.

## Sources

- https://linear.app/ — homepage: tagline, "40,000+ product teams", OpenAI/Ramp/Opendoor quotes, AI-era positioning
- https://linear.app/docs — docs index (concept areas, Linear basics list)
- https://linear.app/docs/parent-and-sub-issues — sub-issue hierarchy, inheritance, rollup automation, bulk creation
- https://linear.app/docs/issue-relations — related/blocked-by/blocks/duplicate, `M`-chords, auto-demote to related
- https://linear.app/docs/triage — triage inbox, `1/2/3/H` actions, responsibility + PagerDuty et al., Triage Intelligence/Rules
- https://linear.app/docs/configuring-workflows — status categories, reserved Duplicate status, default status, auto-close/archive
- https://linear.app/docs/projects — projects, lead, milestones, timeframe precision, one-project-per-issue, initiatives rename
- https://linear.app/docs/use-cycles — cycle duration, rollover, cooldowns, capacity dial, sub-team inheritance
- https://linear.app/docs/initiatives — initiative grouping, health colors, updates, plan gating
- https://linear.app/docs/priority — five fixed levels, Urgent notification, global drag ordering
- https://linear.app/docs/estimates — four scales, extended variants, unestimated=1, no hours
- https://linear.app/docs/labels — label groups (250 cap)
- https://linear.app/docs/creating-issues — `C`/`V`, templates, URL params, email intake, drafts
- https://linear.app/docs/inbox — notifications, snooze/reminders, shortcuts, 2,000 cap
- https://linear.app/docs/my-issues — four tabs, focus ordering
- https://linear.app/docs/favorites — favoriteable object types, folders, `O F`/`Alt+F`
- https://linear.app/docs/mcp — MCP transport, auth, scopes, SSE deprecation
- https://linear.app/changelog/2026-02-05-linear-mcp-for-product-management — new MCP tools, nested sub-issues display, team retirement
- https://linear.app/changelog/2025-05-01-mcp — original MCP announcement (search-result summary)
- https://linear.app/docs/linear-agent — Linear Agent entry points, skills, loops, guidance
- https://linear.app/docs/agents-in-linear — agents as app users, delegate vs assignee, admin controls
- https://linear.app/developers/agents — Agent API: OAuth scopes, AgentSessionEvent webhooks, activities, preview status
- https://linear.app/changelog/2025-05-20-linear-for-agents — Agent API announcement (search-result summary)
- https://linear.app/ai — AI positioning: agent, coding sessions, triage automation, "every agent action leaves a record"
- https://linear.app/asks — Asks intake: Slack/email/forms, AI duplicate detection, SLAs, bidirectional sync
- https://linear.app/changelog/undo-actions — undo/redo of nearly all operations incl. batch
- https://linear.app/changelog/2021-03-25-keyboard-shortcuts-help — `?` shortcuts help (search-result summary)
- https://linear.app/changelog/page/13 — emoji icons for teams/projects/custom views
- https://linear.app/changelog/2020-12-04-themes — custom themes
- https://linear.app/changelog/2024-03-20-new-linear-ui — 2024 UI overhaul, contrast, Magic Blue
- https://linear.app/docs/account-preferences — theme presets/custom/system
- https://linear.app/method — Linear Method principle list (Direction / Building)
- https://linear.app/now/scaling-the-linear-sync-engine — Artman sync-engine talk announcement (June 2023)
- https://linear.app/download — desktop (macOS/Windows), mobile apps
- https://linear.app/docs/integration-directory — 250+ integrations
- https://keycombiner.com/collections/linear/ — aggregated keymap (cross-checked against official docs pages)
- https://linear.app/docs/editor, https://linear.app/docs/select-issues — official editor/selection shortcuts
- https://marknotfound.com/posts/reverse-engineering-linears-sync-magic/ — third-party sync-engine analysis
- Refresh 2026-11-14 sources:
  - https://linear.app/changelog — index of headline posts Aug–Nov 2026
  - https://linear.app/changelog/2026-09-03-priority-inbox — Priority inbox, app approvals, fuzzy Cmd+K, Cmd+N, filters
  - https://linear.app/changelog/2026-09-14-loops-for-product-management — Loop triggers, callouts, MCP team fields
  - https://linear.app/changelog/2026-09-24-new-controls-for-linear-coding-agent — adaptive routing, secrets, open-weight models, lead teams, durable IDs
  - https://linear.app/changelog/2026-10-08-stacked-pull-requests — stacked PRs, live diffs, AI credit explorer + spend limits, PKCE S256, webhook quotas
  - https://linear.app/changelog/2026-10-22-slack-and-github-loops — Slack/GitHub loop triggers, templates, reasoning levels, Figma MCP, multi-select label groups
  - https://linear.app/changelog/2026-11-04-mobile-diffs — Diffs on mobile (headline only)
  - https://linear.app/changelog/2026-11-12-bring-your-own-key — BYOK for coding agent, agent session attachments, API changes
  - https://linear.app/changelog/2026-08-20-coding-environments, https://linear.app/changelog/2026-08-13-team-initiatives, https://linear.app/changelog/2026-06-11-coding-sessions, https://linear.app/changelog/2026-05-27-linear-diffs — pre-cutoff context (the last two known from search results only)
  - https://linear.app/docs/mcp, https://linear.app/developers/agents — current MCP/Agent API docs (re-read 2026-11-14)
  - https://github.com/linear/linear/issues — reaction-sorted via `gh api search/issues` (2026-11-14)
  - https://hn.algolia.com/api/v1/search?query=linear.app&tags=story — HN signal check (negligible engagement)
