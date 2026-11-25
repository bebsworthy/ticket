# Spec: a read takes the start of a ticket id

ADR 0005 §3.5. A command that only reads accepts the start of a ticket id when exactly one ticket has it. A command that writes needs the whole id, as today.

## What is accepted

For the project `TCK`, in this order:

1. **As today**: the whole id in any case, then a legacy alias. Deleted tickets included. Nothing that resolves today changes.
2. **A whole suffix without the code** (`w9zq`): read as `TCK-w9zq`. Deleted tickets included, as with the code written.
3. **The start of an id**, with the code (`TCK-w9z`) or without (`w9z`), any case: the one live ticket whose id starts so.

- A part is the suffix only: at least 3 characters, all of the id alphabet (no `i l o u`), at least one letter. Digits alone stay the legacy ids: `004` and `TCK-004` are refused, and `0042` without the code too.
- **The start, not any part**: the rule of the palette (`lookup.rs`), so one text names the same tickets in both. Two differences, both stricter: the palette takes 2 characters after a written-out code, and finds parts of other projects.
- **Deleted tickets** are never the answer to a start and do not make one ambiguous (palette: the same).
- **Other projects**: a written-out code that is not this project's stays not-found; a part without a code is looked for in this project (`--project`) only.
- **Letters-only ids** (TCK-xm9z): a word like `map` is a part now. `ticket task new` stays the create command, and so does every other word clap knows; `task TCK-new` reaches such an id. `search`, `changes --since`, stream names and theme slugs take no ticket id and do not change.
- No match: the not-found error of today, unchanged.

## Several matches

Exit 1, `invalid`, nothing printed on stdout:

```
error: map is the start of several ticket ids in project TCK — write more of it:
  TCK-mapk · Title one [todo]
  TCK-mapq · Title two [done]
  … and more
```

Open tickets first, then by id; 8 at most. `--json`: `details.partial_ids: [{"given", "matches": [{"id", "title", "status"}], "more": bool}]`. An open ticket does not win over closed ones.

## What is printed

The full id, as today (the paste-ready `question template` and `report template` too). When the id was not whole, one stderr line `note: w9z is TCK-w9zq · Title` (`data.notes` with `--json`, the existing channel), because `desc get` and the lists print no id. stdout is byte for byte that of the whole id.

## Commands that read (they take a part)

- `task <ID>`
- `task <ID> desc`, `spec`, `report` (bare and `get`), `report template`
- `task <ID> comment list`
- `task <ID> question list`, `question template`
- `task <ID> links`, `task <ID> brief`
- `task <ID> asset list`, `asset get`, `asset versions`
- `list --parent <ID>`
- `similar <ID>`

There is no `history` command; `search`, `changes`, `next`, `ready`, `order get`, `stream`, `doc comment list` and `project questions` take no ticket id. `asset get -o` writes the caller's file and nothing of the tracker. A path, stored text or id from stdin or a file is never a read.

## Commands that write (they refuse a part)

`task <ID>` + `update` (its `position` target too), `edit`, `move`, `claim`, `heartbeat`, `reclaim`, `unclaim`, `delete`, `restore`, `desc|spec|report set|append|patch`, `comment add|close|reopen|edit|remove`, `question add|answer|approve|unapprove|unanswer|clarify|unclarify|resolve|reopen|edit`, `link add|remove` (both ids), `asset add|replace|update|remove`; `task new --parent`; `order set` and `stream set` (stdin); `sync --keep-file|--keep-db <ID>:…`.

The error is that of today, then what the id may mean; exit code and `error.code` stay:

```
error: ticket TCK-w9z not found in project TCK — check the id, or run `ticket list`
TCK-w9z is not a whole ticket id, and a command that writes needs one. It may mean:
  TCK-w9zq · Title [todo]
```

`--json`: `details.partial_ids` as above, beside the details there are. It is added to any error of a write whose id is not whole, so `edit` without a terminal says it too. CLI only.

## Never stored

A part is turned into the id before the core runs, so no core sees it. No read command has a side effect that could keep it: none takes the mirror lock, imports, adopts, marks, leases or keys; `changes --mark` takes no id.

## Where

- `ids::part` (pure): the form. `Store::resolve_read_id`, beside `resolve_ticket_id`: the resolution. Its one caller is `read_id.rs`, which the read `cmd_*` wrappers use; the `*_with` cores, and so the server, keep `resolve_ticket_id`.
- `TaskIdCommand::only_reads` (exhaustive) decides for the suggestion.
- HTTP API: unchanged, exact ids.

## Tests

- `ids::part` table; `resolve_read_id`: order, deleted, alias, other project, cap.
- CLI walk over `live_command_paths()`: every path is in the table as a read, a write or without an id. Reads: stdout equal to the whole id's, the note, nothing written. Writes: exit ≠ 0, names the full id, nothing written, part in no table and no file.
- Ambiguous, too short, digits, deleted, other project, `new`.
- Source scan: `resolve_read_id` has one caller.
- HTTP: every route with an id answers a part with 404 and no suggestion.
- Goldens: help (MD_FMT_VERSION 36).
