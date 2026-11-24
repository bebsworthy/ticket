## What

`ticket changes [--since <point>] [--mark]` and a "Since your last visit" panel on the ticket views (board, list, timeline, plan), on one core (`src/changes.rs`).

## One change model

A **baseline** is what was known at the point: per ticket its title, status, tombstone, status entries (`status@time`) and discussion event ids. `diff(baseline, now)` is one function. Three ways to get a baseline:

- **git ref** (anything that is not `last` or a date): the mirror at that commit (`ticket.md`, `history.log`, `discussion.jsonl`), read with `rev-parse`, `log`, `ls-tree` and `cat-file --batch`. It reports what the committed mirror did not hold yet, so a write made before the commit but committed after it counts, and so does an older change that came with a later pull. A ref from before `discussion.jsonl` / `status_changed` existed is judged by its commit time for what its files do not say. No mirror at the ref although tickets are older than it: exit 1.
- **date** (`YYYY-MM-DD`, `YYYY-MM-DDTHH:MM[:SS]Z`, UTC): what is stamped after it. Titles and restores have no stamps, so a date lists no retitles (`retitled: null`) and no restores; purges come from `_purged.log`.
- **last**, the default: the baseline saved by the reader's last mark (a new database-only table `change_marks`, keyed by reader). A saved baseline, not a time: an older change that arrives with a pull is still new, and two changes in one second do not hide each other.

## Facts

created · closed · moved · retitled · deleted (purged, restored) · new questions · answered questions · new comments. Newest first inside each group. A ticket created and deleted since is not listed. A move shows `from → … → to` and its reason notes. A created ticket that moved on is also in closed/moved. Removed comments are not listed.

## Marks

- `--since last` never moves the mark. `--mark` saves the state that was just printed (with any `--since`).
- Key: `actor:<actor>` for the CLI (an agent and its human have different actors; an unknown actor is one key of its own), `web` for the panel: a CLI mark never clears the panel.
- No mark yet: one line that says how to set one, exit 0.
- `GET …/changes` sets the `web` mark the first time (nothing is announced for what came before); `POST …/changes/seen {"token"}` moves it, where the token names the state the panel showed. A stale token is 409 and nothing moves.

## Panel

A `Changes` button in the filter row (always there, so the board never shifts) with the count of changes that are not the human's own; it opens a panel above the view: heading, groups, "Mark as seen". Only "Mark as seen" moves the mark. Live through SSE (`/api/changes` is invalidated by task, comment, question and the new id-less `changes` event).

## Errors

Unknown ref or malformed date: exit 1 `invalid`, with the three accepted forms. Not a git repository, no mirror at the ref: exit 1.

## Out of scope

Persisted events and unread dots (TCK-9trw), the status brief (TCK-2h35), per-ticket activity (TCK-tawn); description, spec, link, theme and asset changes.

## Tests

Store (marks), commands (each fact × each baseline, golden output), CLI wiring (real git, errors, `--mark` per actor), server (routes, stale token, SSE), SPA unit, e2e.
