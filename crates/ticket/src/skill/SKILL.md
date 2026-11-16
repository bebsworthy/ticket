---
name: ticket
description: Track work in the Ticket CLI for this project — create, read, and update tickets, ask the human questions, and report status. Use whenever planning, picking up, updating, or summarizing tasks or work items, instead of tracking them in chat.
---

# Ticket — task tracker for coding agents

Ticket is a deliberately simple, single-user task tracker that lives in this
repository: one binary, one embedded SQLite database per project, and a
git-friendly markdown mirror of every ticket. The CLI speaks markdown
natively (`--json` when you must parse), and carries a built-in question
loop for human decisions. Track all work here — never in chat scrollback.

## Commands

Every command has full `--help`. `t` is an alias for `task`; `<ID>` is the
ticket id (e.g. PRJ-k3v9 — a short hash; a pre-migration id like PRJ-0042
still resolves to its ticket). `similar`/`index` (embedding search) are hidden
unless the binary was built with `--features embeddings`. The command tree:

```text
ticket init
ticket serve
ticket project list
ticket project show
ticket project register
ticket project unregister
ticket task new
ticket task <ID>
ticket task <ID> update
ticket task <ID> edit
ticket task <ID> move
ticket task <ID> claim
ticket task <ID> unclaim
ticket task <ID> delete
ticket task <ID> restore
ticket task <ID> desc
ticket task <ID> desc get
ticket task <ID> desc set
ticket task <ID> desc append
ticket task <ID> spec
ticket task <ID> spec get
ticket task <ID> spec set
ticket task <ID> spec append
ticket task <ID> comment add
ticket task <ID> comment list
ticket task <ID> comment close
ticket task <ID> comment reopen
ticket task <ID> comment edit
ticket task <ID> comment remove
ticket task <ID> question add
ticket task <ID> question list
ticket task <ID> question answer
ticket task <ID> question approve
ticket task <ID> question unapprove
ticket task <ID> question unanswer
ticket task <ID> question clarify
ticket task <ID> question unclarify
ticket task <ID> question resolve
ticket task <ID> question reopen
ticket task <ID> question edit
ticket task <ID> link add
ticket task <ID> link remove
ticket task <ID> links
ticket task <ID> asset add
ticket task <ID> asset list
ticket task <ID> asset get
ticket task <ID> asset remove
ticket task <ID> brief
ticket list
ticket order
ticket order get
ticket order set
ticket next
ticket plan
ticket plan set
ticket plan ready
ticket plan claim
ticket plan release
ticket plan clear
ticket search
ticket similar
ticket index status
ticket index build
ticket theme list
ticket theme add
ticket theme rename
ticket theme delete
ticket sync
ticket skill install
ticket skill uninstall
ticket version
```

Bulky payloads (JSON patches, markdown bodies, JSONL batches) arrive on
**stdin**, so shell quoting never fights the payload:

- `ticket task <ID> update` with a JSON merge patch over `title`, `status`,
  `theme`, `release`, `position`, `assignee` — e.g. `{"status":"doing"}`;
  add `"expect_revision":"<revision>"` (from the `--json` view you read) to
  refuse the write with exit 1 if the ticket changed since
- `ticket task <ID> spec set` (or `desc set`, `… append`) with the markdown
- `ticket task <ID> question add` with one JSON object per line, e.g.
  `{"question":"Use A or B?","suggestions":[{"text":"A"},{"text":"B"}]}`
  (`suggestions` is optional; each one is an object with a `text` field);
  optional keys: `context` (markdown: why you ask), per suggestion `detail`
  (markdown) and `recommended: true` (at most one), `default` (1-based:
  what you do if nobody answers), `blocking`, `multiple`

## Data model in brief

- **Statuses** (always lowercase): `idea` · `backlog` · `todo` · `doing` are
  open; `done` · `canceled` are closed. New tickets start in `todo`.
- **Description** (`desc`) says what and why, for the human; **spec**
  (`spec`) holds the technical plan and your working notes.
- **Themes** are a registry: `--theme <slug>` and `{"theme": …}` only accept
  a slug listed by `ticket theme list` (`ticket theme add <name>` creates
  one — ask before inventing themes).
- **Links**: `blocks` / `blocked-by` / `related` / `parent`
  (`ticket task <ID> link add <kind> <OTHER-ID>`).

## Output contract

- Default output is **markdown** with a stable section order and the ticket
  ID always visible; the format is a versioned contract you may parse.
- `--json` switches any command to the envelope
  `{"ok":true,"data":…}` / `{"ok":false,"error":{"code","message","details"}}`.
- Field mutations print the updated ticket plus `changed: field: old -> new`
  lines; content writes (`desc`/`spec`) and link changes print a one-line
  summary — verify writes from the command output.
- Advisory lines go to **stderr** — `note: …`, `hint: …`, and the
  parent-status `warning: …` lines — and never change the exit code; mirror
  drift / conflict lines on a write come with exit 2.

Exit codes:

| code | meaning |
| --- | --- |
| 0 | success — including "nothing found" answers such as an empty `ticket next` |
| 1 | error — read the `error:` line / JSON envelope; a usage error (unknown command or flag, conflicting flags) is code `usage`: check `--help` |
| 2 | needs attention — mirror drift or a mirror conflict on a write, a write refused over an unadopted backlog (run `ticket sync`), `ticket sync` with conflicts left, `task <ID> edit` without a terminal. Nothing else exits 2. Open questions never change the exit code |

## Workflow etiquette

1. **Pick up work by claiming it.** `ticket next --claim` takes the first
   unblocked, unassigned todo ticket for you — assignee + `doing` in one
   atomic step (`--brief` prints its full briefing). If another agent
   claims it first, it moves on to the next one; exit 1 only means every
   candidate was taken. Claim a specific ticket with
   `ticket task <ID> claim` (exit 1 = someone already holds it: pick
   another, never take it over), and `ticket task <ID> unclaim` when you
   stop without finishing (then `move todo`). Your identity is
   `TICKET_ACTOR`, else `git config user.name` — **set `TICKET_ACTOR` to
   a name of your own** (e.g. `TICKET_ACTOR="agent-auth"`) when several
   agents share one checkout or git identity. Plain `ticket next` only
   names a ticket. `ticket list` shows the whole queue
   and `ticket search <query>` finds tickets by content. Read a ticket with
   `ticket task <ID>`; `ticket task <ID> brief` is the paste-ready briefing
   for handing it to a sub-agent.
2. **Create → analyze → ask.** `ticket task new <title>`, put the what/why in
   `desc set` and the plan in `spec set`, then batch your questions for the
   human in one `ticket task <ID> question add` call.
3. **Never poll.** Questions are answered asynchronously by the human. Do
   not spin on `question list`; continue other work or end your turn.
4. **Read answers with `question list`.** `ticket task <ID>` only counts the
   open questions; `ticket task <ID> question list --status answered` shows
   the answers. Act on an answer, then
   `ticket task <ID> question resolve <qid>` so it leaves the open loop.
   If the human later reverses a decision you already resolved, never leave
   the old answer standing as the decision of record:
   `ticket task <ID> question reopen <qid>` (clears approvals), record the
   new decision with `question answer`/`approve`, act on it, then resolve
   again. To reword an open or answered question (more context, clearer
   options), pipe the whole question again, in the `add` format, into
   `ticket task <ID> question edit <qid>` — same id, the discussion stays
   in one place; changed options clear the human's approvals. When the
   human asks for more context, the question shows `clarify` (with their
   note) in `question list`, `ticket task <ID>` and `brief`, and
   `ticket next` names every flagged question first (`clarify requested:
   …`): answer it with `question edit` — the edit clears the flag
   (`question unclarify <qid>` when the context is already there). Until
   you resolve, the human may change their decision (switch or withdraw
   an approval, clear the answer): always act on the latest one.
5. **Handle review comments.** Humans comment on spans of the description or
   spec (mostly from the web UI); `ticket task <ID>` shows the open count.
   Read them with `ticket task <ID> comment list --status open`, address
   each, then `ticket task <ID> comment close <cid>`.
6. Keep status honest: claim (or `move doing`) when you start, `move done` only when
   the acceptance criteria hold, `move canceled` for work that will not
   happen.
7. **Board order is the priority order.** Each open column (idea, backlog,
   todo, doing) is ordered top to bottom; `ticket list` prints it (the `#`
   column is the position in the column). To reprioritize, state the order
   you want in one call — `ticket order todo set` with IDs one per line on
   stdin (listed ones go first, the rest keep their order) — or
   `ticket task <ID> move <status> --top` for a single ticket.
8. Description and spec changes go through `desc`/`spec set|append` — never
   edit the mirror files by hand, and never use `task <ID> edit` (it needs a
   human's terminal).
9. Splitting a feature: file each implementation ticket under it with
   `ticket task new --parent <FEATURE-ID> <title>` (or
   `ticket task <ID> link add parent <FEATURE-ID>`; one parent per ticket).
   `ticket list --parent <FEATURE-ID>` is the feature's queue. The parent's
   status stays yours to move: act on the `note:`/`warning:` lines a child
   move prints (they carry the exact `ticket task … move …` fix).
10. Removing a ticket: `ticket task <ID> delete` is a soft delete that
    `restore` undoes. Never `--purge` — it destroys the ticket and its
    comments, questions and links for good; leave that to a human.

## Parallelize the backlog (orchestrating N implementers)

A **plan** splits work into **streams** — ordered lists of tickets — that
separate implementers can work through at the same time. It is advisory
sequencing kept in the database only: it never moves a ticket, never adds
a `blocks` link, and you may rewrite it whenever it stops matching
reality. One plan per project.

1. **Inspect** the queue: `ticket list --status todo` (and `ticket task
   <ID>` where the scope is unclear).
2. **Group** tickets that touch the same area (files, module, schema) into
   one stream, in the order they should land; tickets in different
   streams must be safe to build in parallel. Order streams with `after`
   when one must finish first (like CI `needs:`).
3. **Write the plan** with `ticket plan set`, markdown on stdin:

   ```text
   ## A
   - PRJ-k3v9 schema change
   - PRJ-m7qa
   ## B after A
   - PRJ-p8dw
   ## C after A
   - PRJ-2fxe
   ## D after B, C
   - PRJ-x4hn
   ```

   Anything after an ID is ignored. Read the `warning:` lines it prints:
   a ticket blocked by one in a later or parallel stream, todo tickets you
   left out (unplanned). `ticket plan` prints the plan with each stream's
   state (`done` · `active` · `ready` · `waiting`), progress and current
   ticket — in the same format, so you can edit its output and pipe it
   back into `ticket plan set`.
4. **Start one implementer per ready stream**, up to N:
   `ticket plan ready` lists them. Give each implementer its own
   `TICKET_ACTOR`; it claims its stream once with `ticket plan claim <S>`
   (exit 1 = someone holds it: take another), then loops
   `ticket next --stream <S> --claim` — claim the stream's current ticket,
   do it, `move done`, repeat. `next --stream` never skips ahead: when it
   prints `next: nothing — …` (exit 0, `data.id: null`) the stream is
   done, waits on other streams, or its current ticket is blocked or held
   by someone else. Stop then, and `ticket plan release <S>` when done.
5. As streams finish, `ticket plan ready` shows the next wave. **Rewrite
   the plan** (`ticket plan set` again — claims of surviving stream names
   are kept) when tickets are added, split or turn out to overlap;
   `ticket plan clear` deletes it.

## Mirror rule (for humans)

`docs/tasks/<ID>-<slug>/{ticket.md,spec.md}` are a readable, git-friendly
projection of the database. Humans may read them freely and even hand-edit
them; the CLI is the write path. Hand-edits are detected, never destroyed:
when only the file changed, the next mutating command (or `ticket sync`)
auto-imports the edit into the database and reports `imported: <path>`.
When both sides changed — or the file will not parse — it becomes a
conflict: `ticket sync` exits 2 and prints the two resolution commands,
`ticket sync --keep-file <path>` (the file wins) or
`ticket sync --keep-db <ID>:<basename>` (the database wins; the hand edit
is archived to `.ticket/lost+found/`). Agents: never hand-edit mirror
files, and surface any sync exit 2 for a human decision. Comments and
questions travel between clones as each ticket's append-only
`discussion.jsonl` event log (never hand-edit it — read comments with
`comment list`, questions with `question list`); `questions.md` is a
generated read-only view that is never imported, local to each clone and
not committed (git-ignored; it may be absent — use `question list`). Comment and question ids
are random (`c-7k2m9xq`, `q-7k2m9xq`): take them from the command output
(`comment add` prints the new id on its first line; `question add` lists
the inserted ids) — never guess them. Old `c-000123`/`q-000045` ids still
resolve. The theme registry travels as `<task_dir>/_themes/<slug>.toml`
and purges as `<task_dir>/_purged.log` — commit both with the rest of the
mirror; never hand-edit `_purged.log`.

In a git worktree, tickets resolve to the main checkout's project, and
mirror files are written there, not on the worktree's branch.

The database is not committed. In a fresh clone (or a `TICKET_WORKTREE=local`
worktree) run `ticket sync` first: until it adopts the committed ticket
directories, every write refuses with exit 2 ("N ticket directories … are
not in the database") and writes nothing; reads work and print a one-line
stderr warning.
