# Reason note on a status change

## Contract

**Event.** `status.note` in `discussion.jsonl`, `v` 3:

    {"v":3,"eid":…,"at":…,"n":…,"op":"status.note","id":"doing@2026-11-24T10:00:00Z","by":…,"text":"…"}

- `id` names the status entry: `<status>@<time>`, a known status and a canonical timestamp.
- `text` is one line of plain text: trimmed, not blank, no control characters or line breaks. At most 500 characters at input; the log reader does not enforce the cap.
- `LOG_VERSION` goes to 3 and is stamped per event: `LogOp::min_version(&self)` is the version a line is written at (3 for `status.note`, 2 for every other discussion op, 1 for the asset log). `v` is in the eid preimage, so a line keeps the version it was written with. A `status.note` below v3 is malformed. Shared with TCK-5mw7 when both land in one release.
- Schema 24: a partial index of the notes, and a level an older binary refuses.

**Which entry a note belongs to** (decided on read, nothing stored):
1. the history entry with that status and time;
2. else the latest entry at or before that time, when it has the same status. That is the entry the fold of `history.log` kept when it dropped a duplicate close (§5.2.1 steps 5 and 6);
3. else none: the note stays in the log and in JSON with its own status and time, and no view shows it on an entry.
Every note is kept, in `(at, n, eid)` order.

**Writing.** In the transaction of the status change: the note names the entry the change ended on. A reason on a write that does not change the status (a second `move doing --reason`) goes on the current entry: it bumps `modified_at`, not the revision, and adds no history entry. A reason without `status` is an error, nothing written. A refused change writes no note.

**CLI.** `--reason <TEXT>` on `move`, `claim`, `update`. The `update` patch and the API PATCH also take a `reason` key (flag and key together: error). `POST …/claim` takes an empty body or `{"reason"}`.

**Advisories.** `todo_without_spec` (on a status change or create), `open_blockers`, and the parent `warning:` messages about the moved ticket (`open_children`, `reopen`) end with a line `Or say why: ticket task <ID> move <status> --reason "…"`. Left out when a reason was given. Never blocks.

**Shown.** `status_notes: [{status, since, text, at, by?}]` (key only when there are any) on `task <ID>`, on mutations and on each `GET /history` row; `status`/`since` are the entry it is shown on. Markdown: a `reason:` line per note on the current entry. The CLI has no listing of past entries. Not in search, `brief` or `list`.

**SPA.** "Add reason" on the warning toasts of board and detail: one line of text, then a PATCH `{status, reason, expect_revision}` after checking the ticket has not moved since. Notes: Timeline bar/close-marker tooltip, and a line on the detail page for the current status.

## Tests
Codec, versions, byte-identical v2 lines, older-reader refusal; replay, duplicates, order, union merge; note on a folded duplicate close; same-status note; update without status; text rules; failed write writes nothing; purge, soft delete, rename; JSON, markdown golden; API PATCH and claim; advisory lines with and without a reason; SPA e2e.
