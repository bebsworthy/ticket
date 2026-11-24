# Definition of ready: default status and the no-spec warning

## Default status
`task new` without `--status` and `POST /api/projects/{CODE}/tasks` without
`status` create in `backlog`. The web composer starts in Backlog unless a lane
`+` presets its lane. Help: `Initial status (default: backlog)`.

## The rule
One predicate: a ticket in `todo` whose spec is blank (`Ticket::todo_without_spec`).
It is not a readiness reason (SPEC §4.4): the ticket stays in the queue.

## Advisory warnings, one shape
`Output.advice: Vec<Advice { kind, message, data }>`, exit-neutral (HTTP 200):
- markdown: `warning: <message>` on stderr (may be several lines);
- `--json` / API: `data.warnings[]` gets `{"kind","message","data"}` objects,
  after the drift strings and before the parent-rule strings. Strings stay strings.

TCK-8aa8 adds its own kind to the same list.

## `todo_without_spec`
`data: {id}`. Fires when a write makes the ticket **enter** todo with a blank
spec: `task new --status todo`, `move todo`, `update {"status":"todo"}`, POST,
PATCH. Not on a write that leaves it in todo, and not on an import or a restore.

```
warning: TCK-x is in todo without a spec — todo means ready to implement.
  Write it now:   ticket task TCK-x spec set <<'EOF' … EOF
  Or park it:     ticket task TCK-x move backlog
```

## Queue reads
- `next`, `next --stream` (with or without `--claim`): the same kind; message
  `TCK-x has no spec — write it before you implement: …spec set…`.
- `ready`: a `no spec: A, B — …` line under the table; `no_spec` on each JSON row.
- `plan`: ` · no spec` on the item and on an unplanned ticket; `no_spec` in JSON.

## Web UI
- Entering todo by a drag, a menu move, or the composer: the toast says the
  ticket has no spec, with `Write spec` (the ticket's spec tab, in edit) and
  `Move to backlog`. A bulk move says how many and offers one `Move to backlog`.
- A `no spec` badge on todo cards and list rows with a blank spec.

## Skill
Create in backlog, write the spec, then move to todo. Picking up a spec-less
todo ticket: the spec comes first.

## Tests
CLI/API defaults; each trigger in markdown and JSON (exit 0, HTTP 200); no
warning with a spec, when already in todo, or for other statuses; next / ready /
plan goldens; composer default, toast actions and badge in e2e.
