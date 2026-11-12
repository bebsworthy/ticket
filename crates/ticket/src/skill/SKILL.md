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
ticket id (e.g. PRJ-0042). `similar`/`index` (embedding search) are hidden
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
ticket task <ID> question resolve
ticket task <ID> question reopen
ticket task <ID> link add
ticket task <ID> link remove
ticket task <ID> links
ticket task <ID> asset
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

- `ticket task <ID> update` with `{"status":"doing"}` on stdin
- `ticket task <ID> spec set` with the markdown on stdin
- `ticket task <ID> question add` with one JSON object per line on stdin

## Output contract

- Default output is **markdown** with a stable section order and the ticket
  ID always visible; the format is a versioned contract you may parse.
- `--json` switches any command to the envelope
  `{"ok":true,"data":…}` / `{"ok":false,"error":{"code","message","details"}}`.
- Mutations print the updated entity (or a diff summary) — verify writes
  from the command output.

Exit codes:

| code | meaning |
| --- | --- |
| 0 | success |
| 1 | operational error — read the `error:` line / JSON envelope |
| 2 | needs attention — mirror drift, unresolved sync conflicts, a human must act (clap also exits 2 on usage errors) |

## Workflow etiquette

1. **Create → analyze → ask.** `ticket task new <title>`, write the plan with
   `spec set`, then batch your questions for the human in one
   `ticket task <ID> question add` call (one JSON object per line on stdin,
   each with optional `suggestions`).
2. **Never poll.** Questions are answered asynchronously by the human. Do
   not spin on `question list`; continue other work or end your turn.
3. When a question shows `answered` (`question list --status answered`),
   act on the answer, then `ticket task <ID> question resolve <qid>` so it
   leaves the open loop.
   If the human later reverses a decision you already resolved, never leave
   the old answer standing as the decision of record:
   `ticket task <ID> question reopen <qid>` (clears approvals), record the
   new decision with `question answer`/`approve`, act on it, then resolve
   again.
4. Keep status honest: `move doing` when you start, `move done` only when
   the acceptance criteria hold.
5. **Board order is the priority order.** Each open column (idea, backlog,
   todo, doing) is ordered top to bottom; `ticket list` prints it (the `#`
   column is the position in the column). `ticket next` picks the first
   unblocked todo ticket (`--brief` for its briefing). To reprioritize,
   state the order you want in one call — `ticket order todo set` with IDs
   one per line on stdin (listed ones go first, the rest keep their order)
   — or `ticket task <ID> move <status> --top` for a single ticket.
6. Spec changes go through `ticket task <ID> spec set|append` — never edit
   the mirror files by hand.
7. Splitting a feature: file each implementation ticket under it with
   `ticket task new --parent <FEATURE-ID> <title>` (or
   `ticket task <ID> link add parent <FEATURE-ID>`; one parent per ticket).
   `ticket list --parent <FEATURE-ID>` is the feature's queue. The parent's
   status stays yours to move: act on the `note:`/`warning:` lines a child
   move prints (they carry the exact `ticket task … move …` fix).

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
files, and surface any sync exit 2 for a human decision. Comments never
appear in the mirror; questions have a generated read-only `questions.md`
view that is never imported. Read them with `ticket task <ID>`.

In a git worktree, tickets resolve to the main checkout's project, and
mirror files are written there, not on the worktree's branch.
