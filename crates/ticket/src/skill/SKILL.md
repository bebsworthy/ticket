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
still resolves to its ticket). To read, the start of an id that one ticket has
is enough (`ticket task k3v`); commands that write need the whole id. `similar`/`index` (embedding search) are hidden
unless the binary was built with `--features embeddings`. The command tree:

```text
ticket init
ticket serve
ticket project list
ticket project show
ticket project register
ticket project unregister
ticket project questions
ticket task new
ticket task <ID>
ticket task <ID> update
ticket task <ID> edit
ticket task <ID> move
ticket task <ID> claim
ticket task <ID> heartbeat
ticket task <ID> reclaim
ticket task <ID> unclaim
ticket task <ID> delete
ticket task <ID> restore
ticket task <ID> desc
ticket task <ID> desc get
ticket task <ID> desc set
ticket task <ID> desc append
ticket task <ID> desc patch
ticket task <ID> spec
ticket task <ID> spec get
ticket task <ID> spec set
ticket task <ID> spec append
ticket task <ID> spec patch
ticket task <ID> report
ticket task <ID> report get
ticket task <ID> report set
ticket task <ID> report append
ticket task <ID> report patch
ticket task <ID> report template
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
ticket task <ID> question template
ticket task <ID> link add
ticket task <ID> link remove
ticket task <ID> links
ticket task <ID> asset add
ticket task <ID> asset list
ticket task <ID> asset get
ticket task <ID> asset replace
ticket task <ID> asset update
ticket task <ID> asset versions
ticket task <ID> asset remove
ticket task <ID> brief
ticket list
ticket order
ticket order get
ticket order set
ticket next
ticket ready
ticket changes
ticket doc comment list
ticket doc comment close
ticket doc comment reopen
ticket stream
ticket stream set
ticket stream ready
ticket stream claim
ticket stream release
ticket stream clear
ticket search
ticket query
ticket similar
ticket index status
ticket index build
ticket theme list
ticket theme add
ticket theme rename
ticket theme delete
ticket template list
ticket template show
ticket template install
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
- `ticket task <ID> spec patch` (or `desc patch`, `report patch`) to change
  part of it: one or more blocks in a quoted heredoc (`<<'EOF'` … `EOF`):

  ```text
  <<<<<<< SEARCH
  text as it is now
  =======
  new text
  >>>>>>> REPLACE
  ```

  SEARCH must match exactly one place, byte for byte (part of a line is
  fine); an empty REPLACE deletes. All blocks apply, in order, or none: exit
  1 names the block that does not match, so read the document again
  (`spec get`) and fix that block. Do not indent the marker lines; when the
  text itself has one, lengthen all three of the block (`<<<<<<<< SEARCH` …)
- `ticket task <ID> question add` with a markdown quoted heredoc
  (`<<'EOF'` … `EOF`): `# question`, the context below it, one `## option`
  per choice with its detail below, optional `---` front matter
  (`default`, `blocking`, `multiple`). `ticket task <ID> question template`
  prints it ready to paste; see **Asking the human** for what goes in it.
  JSONL is also accepted (first char `{`), one object per line: keys
  `question`, `context`, `suggestions[].text`/`detail`/`recommended`,
  `default`, `blocking`, `multiple`

## Data model in brief

- **Statuses** (always lowercase): `idea` · `backlog` · `todo` · `doing` are
  open; `done` · `canceled` are closed. New tickets start in `backlog`;
  `todo` means ready to implement, with a spec.
- **Templates**: use `--template <name>` when the project has one that fits
  (`ticket template list`). It fills the description and, with headings and
  comments only, the spec; such a spec counts as none until you write in it.
- **Description** (`desc`) says what and why, for the human; **spec**
  (`spec`) holds the technical plan and its notes; **report** (`report`)
  says what happened (**Reporting the work** below).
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
  lines; content writes (`desc`/`spec`/`report`) and link changes print a
  one-line summary — verify writes from the command output.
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
   ready todo ticket for you — assignee + `doing` in one
   atomic step (`--brief` prints its full briefing). Ready: no open ticket
   blocks it or a parent of it, no open blocking question, no assignee. If another agent
   claims it first, it moves on to the next one; exit 1 only means every
   candidate was taken. Claim a specific ticket with
   `ticket task <ID> claim` (exit 1 = someone already holds it: pick
   another, never take it over unless its lease expired; a `warning: … open blockers` means other work
   comes first: read it before you go on), and `ticket task <ID> unclaim` when you
   stop without finishing (then `move todo`).
   **Leases.** In unattended work, where you may be killed and nobody would
   notice, claim with `--ttl` (`ticket next --claim --ttl 2h`): about twice
   the time you go between two heartbeats, not the length of the whole task.
   Then run `ticket task <ID> heartbeat` at every natural stop (a test run, a
   commit); it costs nothing and touches no file. If it exits 1 with
   `conflict`, someone else has the ticket now: stop, and do not push. Leave
   `--ttl` out when your human is watching the session, or when you cannot
   heartbeat: a claim without a lease is yours until you release it. The
   project may set a default (`claim_ttl`): when `claim` prints a `lease:`
   line, heartbeat. `next` and `ready` name leases that expired;
   `ticket task <ID> reclaim` takes one over (exit 1 = it still runs, or
   someone was faster). Read what the last holder left — branch, diff,
   comments — before you go on. Never reclaim only because a ticket looks
   idle: without an expired lease it is not yours to take. Your identity is
   the detected agent plus your human's git name (`agent:claude for Ada`).
   **Set `TICKET_AGENT` to a name of your own** (e.g. `TICKET_AGENT=auth`,
   recorded as `agent:auth for Ada`; lowercase letters, digits and `._-`)
   on every call when several agents share one checkout, or when you are
   not detected. `TICKET_ACTOR` overrides all of it and is used verbatim —
   leave it to humans. Plain `ticket next` only
   names a ticket. `ticket ready` lists every ready ticket (`--explain`:
   and why the others are not); `ticket list` shows the whole queue
   and `ticket search <query>` finds tickets by content. `ticket query` keeps
   the tickets that match every `key:value` term (`--help` has the keys):
   `ticket query 'under:PRJ-k3v9 is:open' --tree`,
   `ticket query 'blocks:PRJ-k3v9 is:open'`. Read a ticket with
   `ticket task <ID>`; `ticket task <ID> brief` is the paste-ready briefing
   for handing it to a sub-agent. **If the ticket you picked up has no spec**
   (`next`, `ready` and `stream` say so), write the spec first: that is the
   first step of the work.
2. **Create → analyze → ask → todo.** `ticket task new <title>` creates it in
   `backlog`; put the what/why in `desc set` and the plan in `spec set`, then
   batch your questions for the human in one `ticket task <ID> question add`
   call (how to write them: **Asking the human** below). `move todo` once the
   spec is written. Entering `todo` without one prints a warning: write the
   spec, or `move backlog`. A create you may have to retry takes
   `--key <any-unique-text>`: the same key again prints the first ticket
   instead of creating a second one.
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
   again. To reword a question, or when the human flags one for
   clarification, edit it in place (**Asking the human** below). Until
   you resolve, the human may change their decision (switch or withdraw
   an approval, clear the answer): always act on the latest one.
5. **Handle review comments.** Humans comment on spans of the description,
   spec or report; `ticket task <ID>` shows the open count.
   Read them with `ticket task <ID> comment list --status open`, address
   each, then `ticket task <ID> comment close <cid>`.
   They also comment on the project's documents (its markdown files), on no
   ticket: `ticket doc comment list` prints the open ones, each with the
   text it is on and where that is in your checkout now (`drifted`: the
   text is gone, `file missing`: the file is). No ticket shows them, so look
   when you start work in a project and when `ticket changes` ends with
   them. Edit the document, then `ticket doc comment close <cid> --note
   "what was done"`; the note is one line, and there are no replies. When a
   comment needs more than an edit, tell the human and leave it open.
6. Keep status honest: claim (or `move doing`) when you start, `move done` only when
   the acceptance criteria hold, `move canceled` for work that will not
   happen. Write the report before `move done` (**Reporting the work**
   below). When a warning does not apply, or the reason is not obvious, say
   why: `--reason "…"` (one line) on `move`, `update` or `claim`; repeating
   `move` with the current status adds it afterwards.
7. **Catch up with `ticket changes`.** It lists what happened to the tickets
   since a point: `--since HEAD~5` (a commit), `--since 2026-11-24` (a UTC
   date), or your own last mark (`ticket changes --mark` saves it; the list
   alone never moves it). Use it when you come back to a project or after a
   `git pull` and `ticket sync`; resuming one ticket is
   `ticket task <ID> brief`.
8. **Board order is the priority order.** Each open column (idea, backlog,
   todo, doing) is ordered top to bottom; `ticket list` prints it (the `#`
   column is the position in the column). To reprioritize, state the order
   you want in one call — `ticket order todo set` with IDs one per line on
   stdin (listed ones go first, the rest keep their order) — or
   `ticket task <ID> move <status> --top` for a single ticket.
9. Description, spec and report changes go through
   `desc`/`spec`/`report set|append|patch` — `patch` for a small change,
   rather than sending the document again. Never edit the mirror files by
   hand, and never use `task <ID> edit` (it needs a human's terminal).
10. Splitting a feature: file each implementation ticket under it with
    `ticket task new --parent <FEATURE-ID> <title>` (or
    `ticket task <ID> link add parent <FEATURE-ID>`; one parent per ticket).
    `ticket list --parent <FEATURE-ID>` is the feature's queue. The parent's
    status stays yours to move: act on the `note:`/`warning:` lines a child
    move prints (they carry the exact `ticket task … move …` fix).
11. Removing a ticket: `ticket task <ID> delete` is a soft delete that
    `restore` undoes. Never `--purge` — it destroys the ticket and its
    comments, questions and links for good; leave that to a human.
12. **Name a ticket by its id and title.** When you write to your human, give
    both at the ticket's first mention in the message, as plain text, not in
    backticks (PRJ-k3v9 Hash ticket ids), and the id alone after that.

## Asking the human

Questions carry the human's decisions, asynchronously. The human decides
from the question alone: no chat scrollback, no code open.
`ticket task <ID> question template` prints the format, ready to paste.

**The standard.** The `#` line is one decidable question. The context
(the text up to the first `##`) says why you ask now, what you found
(file:line, measurements, links) and what breaks or costs what. Each
option (`## title`) says in its body what choosing it means: the
effect, the cost, the risk. A table, pros/cons bullets or a diagram are
fine when they explain faster; nothing parses them. Mark at most one
option `(recommended)` and say why in its body. Set `default` when you
will go ahead with an option if nobody answers. One concern per
question, and batch related ones in one call (several `#` in one
heredoc; front matter only applies to a call with one `#`, so a question
that sets `default`, `blocking` or `multiple` goes in its own call, or
batch as JSONL). `question add` warns about a missing context or option detail:
fix the question, don't ignore the warning.

**Worked example.** Bad — it prints two warnings, and the human has to
come back and ask what A and B even are:

```text
# Use A or B?
## A
## B
```

Good:

````sh
ticket task PRJ-k3v9 question add <<'EOF'
---
default: 1
---
# Invalidate the search cache on every write, or on a 500 ms debounce?

Every write clears the search cache (`search.rs:212`). A `ticket sync`
of a 400-ticket clone does ~180 writes/s, so the cache is rebuilt ~180
times a second and the sync takes 9.4 s instead of 2.1 s. The web UI
learns about writes over SSE:

```mermaid
sequenceDiagram
    CLI->>Store: write
    Store->>Index: reindex
    Index-->>SPA: SSE change
```

## Debounce by 500 ms (recommended)
Writes inside one 500 ms window share a rebuild, so the sync is back to
~2.1 s. A search in that window can miss the newest write; the SSE
event still arrives and the UI refreshes once the window closes. I
recommend it: nobody searches mid-sync, and the slow sync hurts daily.

| | sync of 400 tickets | search freshness |
| --- | --- | --- |
| every write | 9.4 s | always fresh |
| debounce | 2.1 s | up to 500 ms stale |

## Invalidate on every write
Keeps today's behaviour: search is never stale, nothing else changes,
and large syncs stay slow (growing linearly with the ticket count).
EOF
````

**When to set `blocking`.** An open blocking question takes its ticket
out of `ticket next` and `ticket ready` until the human decides. Set
`blocking: true` only when you will not proceed on this point without
an answer: an irreversible or costly choice (schema or public contract,
deleting data, spending money), or a product call you have no basis to
make. Then continue with other work, or end your turn; never poll.
Otherwise leave it off, set `default`, proceed with the default, record
in the report that you took it, and act on the answer when it comes: a
question without `blocking` never holds its ticket back.

**When to set `multiple`.** Set `multiple: true` only when the options
are not alternatives — the human may sensibly take several at once
("which of these cleanups should I do?", "which platforms must the
release cover?"). Then each option must stand alone, approve adds
instead of replacing, and you act on every approved option. Leave it
off for a choice between alternatives (the default): approve then
replaces, so the human can change their mind. Never use `multiple` to
mean "A plus part of C" — that is a free answer. A multiple question
needs at least two options; `default` and `(recommended)` still name a
single option.

**Editing, and answering a clarify flag.** When the human asks for more
context, the question shows `clarify` (with their note) in
`question list`, `ticket task <ID>` and `brief`, and `ticket next`
names every flagged question first (`clarify requested: …`): the
question was not decidable. Rewrite it in place — pipe the whole
question, in the `add` markdown form with exactly one `#`, into
`ticket task <ID> question edit <qid>`. Address the note in the context
or option bodies, keep the qid, and never re-ask it as a new question
or answer it in chat. The edit clears the flag
(`question unclarify <qid>` when the context is already there). Editing
also works on an answered question, but changing its options (or
`multiple`) clears the human's approvals and the question is open
again — do that only to fix a real mistake or answer a clarify, and say
in the context what changed.

**Images**: reference local files (`![alt](./shot.png)`) and they
upload as ticket assets; don't paste base64.

## Reporting the work

The report (`ticket task <ID> report`) says what happened: the result, the
decisions you took, what you left out, what you checked.
`report template` prints the form.

- **Decide or ask.** Ask before building when the choice is costly to undo,
  changes a contract, deletes data, spends money, or contradicts the spec or
  an earlier answer. Otherwise decide, build and report it. Never ask
  whether what you already built is OK.
- **Decisions:** the most debatable first. Say what you chose over what, why,
  what undoing it costs, and the source: `my call`, a question id, or
  `told in chat`. Never write that the human approved something they did
  not.
- **While you work:** `report append` decisions as you take them, and
  handover notes if you stop early. Before `move done`, tidy it into a
  report with `report set`.
- **Checked:** what you ran, and what you did not cover.
- A small ticket needs one line. Facts that outlive the ticket belong in the
  project's docs; link to them.
- Reviewers comment on the report. Fix it or ask a question, then close the
  comment.

## Agreed artifacts

When the human agrees a mockup, diagram, schema, sample output or any
other artifact, attach it to the ticket **in the same turn** — never leave
it only in chat or a scratch file:

    ticket task <ID> asset add mockup.html --caption "Question page mockup — agreed 2026-11-14"

`asset add` prints a `reference:` line (image syntax for images and SVG,
a link for everything else); put it in the description or spec
(`desc append` / `spec append`) next to the decision it records.

- **Source over pictures.** Attach the HTML, SVG, mermaid (`.mmd`),
  markdown or JSON source: it is reviewable and diffable. Add a
  screenshot beside it when that helps.
- **Superseded versions stay.** When a new version is agreed, attach it
  as a new asset and move the link to it; never remove the old one.
  `asset replace` is for drafts and corrections: a new *agreed* version is
  a new asset, because a replace leaves the old bytes only in git history.
- The caption says what was agreed and when. `ticket task <ID> brief`
  lists every asset, so the implementer starts from the agreed artifact.

## Parallelize the backlog (orchestrating N implementers)

Split the work into **streams** (work streams): ordered lists of tickets
that separate implementers can work through at the same time. They are
advisory sequencing kept in the database only: they never move a ticket,
never add a `blocks` link, and you may rewrite them whenever they stop
matching reality. One set of streams per project.

1. **Inspect** the queue: `ticket list --status todo` (and `ticket task
   <ID>` where the scope is unclear). `ticket stream` marks the tickets that
   still need a spec (`no spec`).
2. **Group** tickets that touch the same area (files, module, schema) into
   one stream, in the order they should land; tickets in different
   streams must be safe to build in parallel. Order streams with `after`
   when one must finish first (like CI `needs:`).
3. **Write the streams** with `ticket stream set`, markdown on stdin:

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
   left out. `ticket stream` prints the streams, each with its
   state (`done` · `active` · `ready` · `waiting`), progress and current
   ticket — in the same format, so you can edit its output and pipe it
   back into `ticket stream set`.
4. **Start one implementer per ready stream**, up to N:
   `ticket stream ready` lists them. Give each implementer its own
   `TICKET_AGENT`; it claims its stream once with `ticket stream claim <S>`
   (exit 1 = someone holds it: take another), then loops
   `ticket next --stream <S> --claim` — claim the stream's current ticket,
   do it, `move done`, repeat. `next --stream` never skips ahead: when it
   prints `next: nothing — …` (exit 0, `data.id: null`) the stream is
   done, waits on other streams, or its current ticket is blocked, waits
   on a blocking question or is held by someone else. Stop then, and `ticket stream release <S>` when done.
5. As streams finish, `ticket stream ready` shows the next wave. **Rewrite
   the streams** (`ticket stream set` again — claims of surviving stream
   names are kept) when tickets are added, split or turn out to overlap;
   `ticket stream clear` deletes them.

## Mirror rule (for humans)

`docs/tasks/<ID>-<slug>/{ticket.md,spec.md,report.md}` are a readable,
git-friendly projection of the database. Humans may read them freely and even hand-edit
them; the CLI is the write path. Hand-edits are detected, never destroyed:
when only the file changed, the next mutating command (or `ticket sync`)
auto-imports the edit into the database and reports `imported: <path>`.
When both sides changed — or the file will not parse — it becomes a
conflict: `ticket sync` exits 2 and prints the two resolution commands,
`ticket sync --keep-file <path>` (the file wins) or
`ticket sync --keep-db <ID>:<file>` (the database wins; the hand edit
is archived to `.ticket/lost+found/`). An asset file is named
`<ID>:assets/<name>`; a hand-renamed one keeps its asset, and a deleted one
is a conflict (`--keep-file` accepts the deletion). Agents: never hand-edit mirror
files, and surface any sync exit 2 for a human decision. Comments and
questions travel between clones as each ticket's append-only
`discussion.jsonl` event log (never hand-edit it — read comments with
`comment list`, questions with `question list`); `questions.md` is a
generated read-only view that is never imported, local to each clone and
not committed (git-ignored; it may be absent — use `question list`). Comment and question ids
are random (`c-7k2m9xq`, `q-7k2m9xq`): take them from the command output
(`comment add` prints the new id on its first line; `question add` lists
the inserted ids) — never guess them. Old `c-000123`/`q-000045` ids still
resolve. Asset ids (`a-7k2m9xq`, printed by `asset add`), captions,
renames and removals travel the same way in `assets.jsonl`; old `a-000012` ids still
resolve. The theme registry travels as `<task_dir>/_themes/<slug>.toml`
and purges as `<task_dir>/_purged.log` — commit both with the rest of the
mirror; never hand-edit `_purged.log`. The comments on documents travel as
`<task_dir>/_docs/comments.jsonl`, the only place they are: commit it, never
hand-edit it, and when `ticket sync` cannot read it, tell the human (neither
`--keep-file` nor `--keep-db` settles it).

In a git worktree, tickets resolve to the main checkout's project, and
mirror files are written there, not on the worktree's branch.

The database is not committed. In a fresh clone (or a `TICKET_WORKTREE=local`
worktree) run `ticket sync` first: until it adopts the committed ticket
directories, every write refuses with exit 2 ("N ticket directories … are
not in the database") and writes nothing; reads work and print a one-line
stderr warning.
