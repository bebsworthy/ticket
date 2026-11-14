# wedow/ticket (`tk`) — research report

- **Status line**: https://github.com/wedow/ticket · MIT · **a single Bash script** (`ticket`, 1,383 lines; needs coreutils, `jq` for `query`, `rg` optional) · created 2026-01-02, last push 2026-11-09 (the last commit on the default branch is 2026-03-15; the latest release is **v0.3.2, 2026-02-03**, 6 releases total), **931 stars**, 42 open issues+PRs · install: `brew tap wedow/tools && brew install ticket`, **AUR package `ticket`**, or symlink the script as `tk` · tests are Gherkin features run with `behave` — VERIFIED (shallow clone: README, CHANGELOG, `ticket` script, features/; GitHub API, 2026-11-14). It predates the Aug-2026 landscape pass but was missed there. It is the project a blog post and HN thread surfaced as a "beads replacement" ([blog](https://blog-6xj.pages.dev/posts/agentic-task-management), [HN 46487580](https://news.ycombinator.com/item?id=46487580), not re-read).

## Why this one matters to `ticket` specifically: name collision
wedow's tool is **also called `ticket`**. It installs an executable named `ticket` (with `tk` as the conventional alias) through Homebrew and the **AUR package name `ticket`**, and it stores data in **`.tickets/`**. Our binary is also `ticket` (crates/ticket, package name `ticket`), with `.ticket/` + `docs/tasks/`. At 931★ it is the better-known "ticket" for agent task tracking on GitHub today. Consequences:
- A user with both installed gets whichever `ticket` comes first on PATH. Agents told "run `ticket --help`" may hit the wrong tool, and both tools are pitched with exactly that AGENTS.md line.
- Package-manager names are already taken on Homebrew-tap and AUR. A crates.io `ticket` name is unverified; check it before publishing.
- Search, SEO and LLM training data will blur the two.
This is a decision for the owner, not a research call. It belongs in the questions inbox: rename, add a distinct alias (e.g. `tkt`), or accept the clash and tell the projects apart in the docs.

## What it is
"The git-backed issue tracker for AI agents", written explicitly as a beads replacement "without the need for keeping a SQLite file in sync or a rogue background daemon mangling your changes". Ships `migrate-beads`. It follows Unix philosophy and Joe Armstrong's "Minimal Viable Program".

## Data model & core concepts
- One markdown file per ticket in `.tickets/<id>.md`, with YAML front matter: `id`, `status` (open | in_progress | closed), `deps: []`, `links: []`, `created`, `type` (bug | feature | task | epic | chore), `priority` 0–4, optional `assignee` (defaults to git user.name), `external-ref`, `parent`, `tags`. The body is `# Title`, a description, then optional `## Design` and `## Acceptance Criteria` sections and timestamped notes (`add-note`).
- **IDs**: a prefix from the initials of the directory name plus 4 random `[a-z0-9]` characters (`nw-5c46`). Partial-id matching (`tk show 5c4`). Using ids as filenames lets IDEs Cmd-click from `git log` straight to the ticket.
- `ready` / `blocked` / `dep tree [--full]` / `dep cycle` over `deps`. `link` is symmetric.
- Walks parent directories to find `.tickets/` (override with `TICKETS_DIR`).

## Human UX
- CLI only; humans read and edit the markdown in their editor (`tk edit`). No TUI and no web UI. Speed and zero setup are the UX.
- **Plugin system**: any `tk-<cmd>`/`ticket-<cmd>` on PATH becomes a subcommand (git-style). `tk super <cmd>` bypasses plugins. Plugins describe themselves with `# tk-plugin:` comments or `--tk-describe`. `ls`, `edit`, `query`, `migrate-beads` were moved out of core into "ticket-extras" plugins.

## Agent / AI integration
- One line in CLAUDE.md/AGENTS.md: "This project uses a CLI ticket system for task management. Run `tk help` when you need to use it." "Claude Opus picks it up naturally from there." No MCP, no hooks, no priming.
- `tk query [jq-filter]` emits JSON for agents. Markdown files are greppable without dumping huge JSONL lines into context.
- A small agent-ergonomics fix: ID lookup trims whitespace because agents passed stray spaces (v0.3.2).

## Standout ideas
1. **Radical minimalism as positioning**: a single script, plain files, no daemon. That got 931★ largely on the "beads is too heavy" sentiment.
2. **git-style PATH plugins** (`tk-<cmd>`) to extend the CLI without growing core.
3. **Directory-initials id prefix + random suffix**, readable in `git log` and clickable in IDEs.
4. Design and acceptance sections as first-class `create` flags.

## Weaknesses
- Development has slowed: no commits on the default branch since 2026-03-15, and the last release was Feb 2026.
- No merge driver, no index or search beyond grep, no UI, no human↔agent loop. Concurrent agents in worktrees can conflict on the same file.
- Bash portability and whitespace edge cases (closed #32: "tk is whitespace-sensitive in Claude").

## Most-requested features (GitHub issues)
Source: `gh api repos/wedow/ticket/issues?state=all`, sorted locally by 👍 and comments, queried 2026-11-14.

| # | 👍 | 💬 | Ask | State |
|---|---|---|---|---|
| [#39](https://github.com/wedow/ticket/issues/39) | 1 | 1 | **draft/pending status for "needs human input / open questions"**, excluded from `ready` | open |
| [#23](https://github.com/wedow/ticket/issues/23) | 1 | 1 | `tk create` should drop straight into the editor | open |
| [#33](https://github.com/wedow/ticket/issues/33) | 0 | 8 | "Branching?": how tickets fit branching strategies | open |
| [#46](https://github.com/wedow/ticket/issues/46) | 0 | 2 | Parent vs deps are confusing | open |
| [#56](https://github.com/wedow/ticket/issues/56) | 0 | 2 | List parent tickets | open |

#39 is unprompted user validation of **ticket's questions loop**. #33 (the busiest thread) is the branch/merge question that ticket's merge driver and mirror answer.

## Implications for ticket
- **Resolve the name collision** (see above). This is the most actionable finding of the Nov-2026 scan.
- wedow's popularity shows how strong demand is for "beads, but light". ticket should keep its first-run path (init → one AGENTS.md line → works) as short as `tk`'s.
- Cheap steals: (a) `ticket-<cmd>` PATH plugins [moderate; CLI tree is a frozen contract, so plugins would sit outside it]; (b) partial-id prefix matching, if not already supported [trivial].

## Sources
- https://github.com/wedow/ticket (GitHub API, 2026-11-14: 931★, MIT, Shell, created 2026-01-02, pushed 2026-11-09; latest release v0.3.2 2026-02-03; last default-branch commit 2026-03-15)
- Shallow clone (scratchpad): README.md, CHANGELOG.md, `ticket` (generate_id, create front-matter writer), features/*.feature
- https://github.com/wedow/ticket/issues/39, /33
- https://blog-6xj.pages.dev/posts/agentic-task-management (search result describing tk as a beads replacement; not read in full)
