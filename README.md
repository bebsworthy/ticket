# AI Use Transparency

This paragraph is the only thing written by a human; this project secondary purpose was to test long horizon development with GLM5.3 and ZCode. [You can read about the process here](./docs/HISTORY.md).

# Ticket

A deliberately simple task tracker for personal projects, built to be the
primary tracking interface for LLM coding agents. One binary, one embedded
SQLite database per project, a git-friendly markdown mirror, and a web UI
served from the same binary.

- **Agents** drive it from the CLI: markdown output by default, `--json` on
  every command, bulky payloads on stdin.
- **Humans** review and answer in the web UI (`ticket serve`) or the CLI.
- **Git** carries the shared state: every ticket is a directory of plain
  files under `docs/tasks/`, designed to merge cleanly across clones and
  branches.

Docs: [SPEC.md](docs/SPEC.md) (behavioral contract) ·
[ARCHITECTURE.md](docs/ARCHITECTURE.md) (how it is built) ·
[DEVELOPMENT.md](docs/DEVELOPMENT.md) (working on it) ·
[CHANGELOG.md](CHANGELOG.md).

## Install (from source)

Requires current stable Rust (the `rust-version` in `Cargo.toml`), plus
Node 24 for the web UI: `just install` builds the UI first and embeds it.
A plain `cargo install` (no node) gives the full CLI, and `ticket serve`
shows a placeholder page instead of the UI (the JSON API works).

```sh
cargo install --path crates/ticket --locked
# optional: local-embedding similarity search (`ticket similar`)
cargo install --path crates/ticket --locked --features embeddings
```

`just install` does the same with a fresh SPA build and the `embeddings`
feature on.

With that feature, ⌘K in the web UI also finds tickets by meaning. The first
time it offers `Enable similarity`, which downloads the model (23 MB) and
builds the project's index; after that `ticket serve` keeps every project's
index fresh by itself (`TICKET_AUTO_INDEX=off` stops that). Nothing is
downloaded without that click or `ticket index build`.

## Quickstart

```sh
cd my-project                # a git repo is recommended, not required
ticket init PRJ              # .ticket/ (config + database), docs/tasks/, registry,
                             #  .gitattributes merge rules, git merge driver
ticket skill install         # agent skill + AGENTS.md/CLAUDE.md usage block

ticket task new "Ship the emitter" --theme cli     # prints the new id, e.g. PRJ-k3v9
ticket task new "Crash on empty input" --template bug   # starts from a skeleton
ticket task PRJ-k3v9 desc set <<< 'Why this matters…'
ticket task PRJ-k3v9 spec set < plan.md             # spec patch changes part of it
ticket task PRJ-k3v9 move todo                     # specified: ready to implement
ticket task PRJ-k3v9                               # show: meta, description, links, counts
ticket list                                        # open tickets in board order
ticket search emitter                              # full-text search
ticket query 'is:ready status:todo modified:7d'    # by key:value terms (--help: the keys)
ticket query 'under:PRJ-k3v9' --tree               # everything below a ticket
```

Ticket ids are short and random (letters only, like `PRJ-mapk`; older ones
like `PRJ-k3v9` have digits), so clones and branches never collide.
Commands that only read take the start of one (`ticket task map`). Statuses: `idea`, `backlog`, `todo`, `doing` (open) and
`done`, `canceled` (closed). A new ticket starts in `backlog`; `todo` means it
has a spec and is ready to implement.

## The agent loop

```sh
ticket next --claim                  # first ready todo → yours, doing
ticket ready --explain               # everything that can start, and why the rest can't
ticket task PRJ-k3v9 brief           # paste-ready briefing: meta, documents, questions, links, linked reports
ticket task PRJ-k3v9 question template   # prints the question format: a heredoc ready to fill in
ticket task PRJ-k3v9 question add <<'EOF'
# Cache per write, or debounce 500 ms?

Sync of 400 tickets takes 9.4 s; the cache rebuild per write is why.

## Debounce (recommended)
Sync back to 2.1 s; search can be ≤ 500 ms stale.

## Per write
Always fresh; sync stays slow.
EOF
ticket task PRJ-k3v9 question list --status answered   # the human answered in the UI
ticket task PRJ-k3v9 question resolve q-7k2m9xq        # acted on it — loop closed
ticket task PRJ-k3v9 report template  # the report's sections: result, decisions, left out, checked
ticket task PRJ-k3v9 move done
```

More of the surface (`ticket --help` and every subcommand's `--help` are
complete):

- **Links:** `task <ID> link add blocks|blocked-by|related|parent <OTHER>`;
  parent tickets group a feature's implementation tickets.
- **Catching up:** `ticket changes --since HEAD~5` (a commit, a date, or your
  own last `--mark`): what was created, moved, closed, asked, answered and
  commented. The web UI's `Changes` button is the same list since your last visit.
- **Comments on documents:** `ticket doc comment list` prints the open comments
  on the project's markdown files; `doc comment close <cid> --note "…"` when done.
- **Board order is priority:** `ticket order todo set` (ids on stdin),
  `move <status> --top|--bottom`.
- **Reasons:** `--reason "…"` on `move`, `update` and `claim` notes why a
  status changed.
- **Coordination:** `task <ID> claim|unclaim`; `claim --ttl 4h` with
  `heartbeat` and `reclaim`, so a claim whose agent died can be taken over
  (`claim_ttl = "4h"` in `.ticket/config.toml`: every agent's claim);
  `TICKET_ACTOR` (else
  `git config user.name`) records who did what, and an agent's writes read
  `agent:<name> for <you>`; `update` takes an
  `expect_revision` precondition.
- **Streams** (work streams): `ticket stream set` (markdown on stdin),
  `stream`, `stream claim <S>`, `next --stream <S>` — ordered lists of
  tickets for several parallel implementers, advisory and database-only.
- **Comments** anchored to a span of the description, spec or report, and
  **assets** (files attached to a ticket; replace or rename one and its
  references keep working).
- **Themes:** a managed registry (`ticket theme add "Tech debt"`).

Every mutation prints the updated ticket (or a `field: old -> new` diff),
so agents verify writes from the output alone. Exit codes: `0` ok ·
`1` error · `2` needs attention (mirror drift, unresolved sync). `--json`
wraps everything in `{"ok":true,"data":…}` / `{"ok":false,"error":…}`.

## The markdown mirror and git

The database is authoritative; `docs/tasks/` is its projection, one
directory per ticket:

```
docs/tasks/PRJ-k3v9-Ship_the_emitter/
  ticket.md          frontmatter (fields, links, rank) + description — hand-editable
  spec.md            the spec — hand-editable
  report.md          the implementation report, once written — hand-editable
  history.log        status history (merge=union)
  discussion.jsonl   comment + question event log (merge=union)
  assets.jsonl       asset event log: ids, names, captions, versions (merge=union)
  questions.md       generated view of the questions — read-only, local (git-ignored)
  assets/            attached files
docs/tasks/_themes/<slug>.toml   the theme registry, one file per theme
docs/tasks/_templates/<name>.md  what new tickets start from — edit them freely
```

Commit `docs/tasks/` and `.ticket/config.toml`; the database
(`.ticket/ticket.db*`) is local and should be git-ignored. A fresh clone
runs `ticket init <CODE>` once to register itself and the merge driver,
then `ticket sync` to build its database from the files.

Hand edits are never destroyed. When only the file changed, the next
mutating command (or `ticket sync`) imports it. When both sides changed, or
the file does not parse, it is a conflict: `ticket sync` exits 2 and prints
the two resolution commands.

```sh
ticket sync                                   # audit + auto-import + conflict list
ticket sync --keep-file PRJ-k3v9:ticket.md    # the hand edit wins
ticket sync --keep-db   PRJ-k3v9:ticket.md    # the database wins (edit archived
                                              #  to .ticket/lost+found/)
ticket sync --keep-file PRJ-k3v9:assets/a.png # an asset file you changed or deleted
ticket sync --repair                          # recreate missing files only
```

`ticket.md` is laid out in blank-line separated field groups and a
field-level merge driver (installed by `ticket init`) settles most
concurrent edits; the event logs merge as unions. Branch switches and
pulls are detected: drift is imported, and anything ambiguous pauses
mutations until `ticket sync`. Linked git worktrees share their main
checkout's project (`TICKET_WORKTREE=local` opts out).

## Web UI

```sh
ticket serve            # http://127.0.0.1:7878 — opens the browser; --no-open, --port N
```

Run it anywhere: inside a project it opens that board, elsewhere a picker of
the registered projects.

Board and list (drag or keyboard between and within columns), ticket detail
with markdown editing, anchored comments on the rendered document, a questions
inbox for answering agents (per project, and `/q` over all of them), themes,
a status-history timeline, the streams, the project's activity (who did what,
newest first), and a ⌘K command palette that also
opens any ticket or question of any project by a pasted or partial id. Docs
shows the project's markdown, as git sees it, with relative links that work,
comments on it, and the editor to change it or write a new one.
Every view updates live over SSE, including after CLI writes and `git pull`. The
same server exposes a JSON API with the CLI's envelope: project routes live
under `/api/projects/<CODE>/…` (no default project), plus the global
`/api/projects`, `/api/health`, `/api/questions`, `/api/lookup` and
`/api/events`. It binds loopback only and has no auth.

### From a phone

`ticket serve` listens on 127.0.0.1 and answers to no other host name unless
you list it. With [Tailscale](https://tailscale.com) on the computer and the
phone, for a computer named `my-mac.example.ts.net` (`tailscale status` shows
yours):

1. Put the name in `~/.config/ticket/serve.toml`, without scheme or port:

   ```toml
   allowed_hosts = ["my-mac.example.ts.net"]
   ```

   Then restart `ticket serve` (the menubar app's server too). It prints the
   names it answers to, and refuses to start on an entry it cannot use.
2. Let Tailscale pass requests on, in one of two ways:

   ```sh
   tailscale serve --bg --http=7878 7878    # http://my-mac.example.ts.net:7878/
   tailscale serve --bg --https=443 7878    # https://my-mac.example.ts.net/
   ```

   The second needs HTTPS certificates turned on for your tailnet, and is the
   one for a browser that insists on https. `tailscale serve status` lists
   what is on; `tailscale serve --http=7878 off` turns the first off.

There is no login. **Anyone your tailnet lets reach that name can read and
change every registered project**, and read every file git sees in it, not
only tickets (a tracked `.env` too). What git ignores is readable where one of
the project's markdown files links to it. They can also edit every markdown
file git sees and create new ones, so they can write such a link, to `.env`
say, and read it. `AGENTS.md`, `CLAUDE.md` and skills are among those files:
**agents follow those, so whoever reaches the server can change what your
agents do.** So share neither the machine nor the port with people you would
not give your laptop to, and never use `tailscale funnel`, which opens it to
the internet. List only names that you control. Any other tunnel or reverse
proxy works the same way if it passes the browser's `Host` header on
unchanged. An SSH port forward to `localhost` needs no setting.

### macOS menubar app

```sh
just install-menubar    # builds Ticket.app into ~/Applications
```

Keeps `ticket serve` running in the background (launchd, restarted after a
crash) and shows in the menu bar how many questions wait for you across all
projects, with a link to each. Nothing starts by itself until you choose so
in its settings. Needs macOS 13 and Apple's Command Line Tools;
`just uninstall-menubar` removes it. Details: [docs/build.md](docs/build.md).

### Claude Code mod

[mods/ticket-links](mods/ticket-links/README.md) links the ticket and question
ids in Claude's replies to the local app.

## Agent skill

`ticket skill install` writes a `SKILL.md` for the detected agent
(`--agent zcode|claude|cursor|all`) and appends a delimited usage block to
`AGENTS.md` and/or `CLAUDE.md` (`--instructions …`). Idempotent; prompts
only on a TTY (`--yes` for scripts). `ticket skill uninstall` removes the
block.

## Development

See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md): the hermetic dev world
(`just dev`), the gates (`just check`), and the test layout.
