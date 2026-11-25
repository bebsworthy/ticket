## Result

Comments on documents are in one committed log, `<task_dir>/_docs/comments.jsonl`, folded on every read. There are no database rows and no migration (schema stays 28). `ticket doc comment list`, `close` and `reopen` read and close them. `ticket changes` ends with the documents that have open ones. SKILL.md and the instruction block (v6) name the command. Markdown format is 35, SPEC is 0.9.78.

- `doc_comment_log.rs`: the ops and the fold. `doc_comments.rs`: the file, the cores (`add`, `edit`, `close`, `reopen`, `remove`, `list`), where each comment is now, and the CLI.
- `comments.rs`: the search for a similar span skips the spans that cannot match. Its results are the same; a test compares it with the plain rule. Ticket comments use it too.
- `sync`: a log that cannot be read whole is one conflict.

## Decisions

### No rows in the database
The documents are files the database knows nothing about, and a cache needs an import, a drift rule and a rule for checkouts that share a database. The cost: a log git threw away is gone. Undo cost: low, a cache can replay the file. Source: my call

### Which log, which documents
The log is the one in the project's task dir, which linked worktrees share. The documents are those of the caller's checkout. A worktree with its own database has its own log. Undo cost: low. Source: ADR 0003 and the description

### Three verbs on the command line
`add`, `edit` and `remove` are for the web UI. `reopen` is there so a wrong close can be undone. Undo cost: low to add verbs, higher to take them away. Source: my call

### The open list in `changes` is a standing list
It shows what is open now, whatever the point and with no mark, and is not counted as a change. `brief` and `next` say nothing. Undo cost: low. Source: the description; `brief` and `next` from q-f2n68gg

### An unreadable log stops only its own commands and `sync`
`--keep-file` and `--keep-db` refuse it, since there is no database side to keep. Git, or an upgrade, is the fix. Undo cost: low. Source: my call

### What can be commented on
UTF-8 markdown up to 1 MiB, which is what the web UI shows, and at least one character of it. Undo cost: low. Source: my call

## Left out

- Server routes, the live event for a changed log and the web UI: TCK-qg4r. Until then the only way to make a comment is the core or a hand-written line, though the help text already says people leave them in the web UI.
- This repository's `ticket init` was not run. The `.gitattributes` line is in the diff, written by hand in the place `ticket init` puts it.
- Found, not fixed: the error of `comments::validate_anchor` for an empty document prints the document's text where its name should be.

## Checked

`just check`, the tests with embeddings, the perf leg, `scripts/e2e-loop.sh` with a new two-clone step, and `just e2e`: all green. The perf leg has a new test for the list.

Not run: an older binary on a project that has the folder. From its code, it ignores `_docs`, and its `ticket init` would take the merge line out of `.gitattributes`. No real project has such a log yet.
