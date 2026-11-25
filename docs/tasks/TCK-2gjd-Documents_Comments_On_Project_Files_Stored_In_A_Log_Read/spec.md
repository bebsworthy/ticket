# Document comments: log, core and CLI

## Storage: one committed log, no database rows

- `<task_dir>/_docs/comments.jsonl` is the only store. It is folded on every read. No table, no migration (schema stays 28).
- Why no cache: the documents themselves are files the database knows nothing about; the log is small; a cache would need an import pass, a drift rule and a rule for checkouts that share one database. The cost: comments follow the git branch as the documents do, and the database does not bring back a log git threw away. A cache can be added later by replaying the file.
- The log is the one in the project's task dir: for a linked worktree the main checkout's, as for tickets (ADR 0003), so every checkout of one database sees the same comments. A checkout with its own database (`TICKET_WORKTREE=local`) has its own.
- Format: the event-log core (`eventlog.rs`), file format version 1. Envelope `v, eid, at, n, op, id, by`; ids `c-` + random lowercase Crockford, at least 7 characters, never all digits, not already in the log.

| op | payload | effect |
|---|---|---|
| `comment.add` | `path, from, to, src, text` | a new open comment |
| `comment.edit` | `text` | the last edit's text |
| `comment.close` | `note` (only when given) | closed, with who, when and the note |
| `comment.reopen` | none | open again, the note is gone |
| `comment.remove` | none | gone; nothing brings it back |

- `path` is relative to the project root, `/` separated, with no `.`, `..`, empty part, backslash or control character. `from`/`to` are `L<line>-C<char>`, 1-based, `from` not after `to`. A line that breaks this is a malformed line.
- Fold: events sorted by `(at, n, eid)`, one per eid, so a union of two logs folds the same in any line order. An edit, close, reopen or remove of an id with no add waits (the add may arrive later). Two different adds of one id are a conflict.
- Write: take the mirror lock, read and fold the file, check the operation, append the line, replace the file atomically. Conflict-marker and blank lines are dropped by the next write. A command that fails writes nothing.
- A missing file is no comments; the first write creates the folder and the file. Nothing else creates them.
- `_docs` has no ticket-id shape, so no scan takes it for a ticket or an extra directory (older builds too).
- `ticket init` adds `<task_dir>/_docs/comments.jsonl merge=union` to its `.gitattributes` block. Without it, the marker lines of a merge are skipped and both sides' lines count.

## Cores

`add`, `edit`, `close`, `reopen`, `remove` and `list`, all in this ticket; TCK-qg4r calls them from the server.

- `add` takes the path, the two positions and the text, reads the document through the path rule of `docs.rs` (markdown, UTF-8, at most the size the web UI shows), checks the positions against it, and takes the quote from the document itself.
- Positions are over the canonical text (LF, no BOM, one newline at the end) and count characters, not bytes: what ticket comments and `lib/markdown/anchor.ts` already use.
- Closing a closed comment, reopening an open one, and acting on an unknown or removed one are errors. An empty text, a note that is empty, longer than the limit of a status reason, or not one line, are errors.

## Reading: where a comment is now

- The documents are those of the caller's checkout: the worktree it runs in, or the project root. The server: the project root.
- Every path of the log goes through `docs::read`. Whatever that refuses (missing, ignored, outside, a link out) is **file missing**, with the recorded position and the quote. Nothing else of such a file is read.
- Otherwise the quote is looked for with the rule of SPEC §4.2 (exact, nearest the recorded position; else a window of the same length and line count that is at least 0.8 alike). Found: the position now. Not found: **drifted**, with the recorded position. The quote is always the recorded one.
- A read writes nothing and takes no lock.
- The search for a similar window must not take seconds on a large file, as it now runs on reads: windows that cannot reach 0.8 are skipped. Same results as before (also for ticket comments).

## CLI

```
ticket doc comment list [<path>] [--status open|closed|all] [--all]
ticket doc comment close <cid> [--note <text>]
ticket doc comment reopen <cid>
```

- `list`: all documents, open comments, by default. Grouped by document, in the order of position. Each has its id, its position, who and when, the quote, the text, the close note, and `drifted` or `file missing`. `--all` adds removed ones. With `<path>` (a leading `./` is fine): that document; a path with no comments that is not a document of the project is an error.
- No `add`, `edit` or `remove`: those are the human's, in the web UI. An agent asks with a ticket question.
- `--json` row: `id, path, date, from, to, src_text, text, status, drifted, file_missing`, and when set `actor, closed_at, closed_by, note, deleted_at`.
- The mutations print one summary line as `task <ID> comment close` does, and write under the same actor rules.

## How an agent finds out

- `ticket changes` ends with the open document comments: one line per document with the count, and the command. It is a standing list, not a difference: it is there with no mark set and whatever the point, it is not counted as a change, and it is left out when there are none. JSON: `doc_comments`. The web panel does not show it. An unreadable log is one note line there and changes no exit code.
- SKILL.md says to list, act, close with a note. The managed instruction block names the list command (block version 6).
- `brief` and `next` say nothing (decided: CLI list only).

## Faults

A log that cannot be read whole (a newer format, a mangled or truncated line, two adds of one id): `ticket doc comment …` fails (exit 1, `conflict`) naming the line and writes nothing. `ticket sync` reports it as a conflict (exit 2, also without writing), and `--keep-file`/`--keep-db` cannot settle it: the fix is git or an upgrade, and the message says so. Ticket commands are not affected.

## Acceptance

- [ ] A log written by two clones merges with union and folds the same on both.
- [ ] Missing file, conflict markers, hand edit, newer format, id collision: as above, each tested.
- [ ] A comment whose path is ignored, outside or missing lists as file missing and nothing of the file is shown.
- [ ] A list in a linked worktree shows the main checkout's comments at the worktree's positions.
- [ ] A read and a failing command leave every file as it was.
- [ ] `changes`, SKILL.md and the block carry it; goldens and `MD_FMT_VERSION` in the same diff; SPEC, CHANGELOG, ARCHITECTURE, CONVENTIONS follow.
