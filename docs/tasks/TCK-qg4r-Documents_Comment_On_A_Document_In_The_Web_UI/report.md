## Result
Text of a project document can be selected and commented on in the web UI, as on a ticket: marks, threads, edit, resolve, reopen, remove, the comments filter. `CommentableDoc` now serves both; `lib/commentSubject.ts` says whose text it is. Comments of a missing, too large or non-UTF-8 document are listed on its page; the tree counts open comments per document and per folded folder, and lists what is not in it (`Also commented`). A closed comment shows its note. Server: comment routes under `/docs/comments`, the hash check of an add, the SSE event `doc_comment`. SPEC 0.9.79 (§7 "Documents", §4.8). No CLI, storage, log or golden change.

## Decisions
### A newer text under an open composer
The span counts as the same place while the text up to the end of its last line is unchanged; else the composer says so, keeps the draft and waits for another selection. Stricter than "the same quote is still there", which could be another place that reads the same. Undo cost: low. Source: my call

### The document stays under a draft
While a comment is written, a deleted file, failing git or an unreadable log does not replace the page; leaving asks, a fragment of the same document does not. Back is not asked, as on tickets. Undo cost: low. Source: ticket (draft), my call (how)

### Dense documents are commented as source
Over 8,000 table cells: the source as lines of text in the page, not the asset viewer (whose lines are not tracked). Undo cost: low. Source: ticket asked that it is commentable

### What the ticket UI does not settle
The bar (count chip and filter) above a document only when it has comments, not sticky; threads named by the file; the note in the thread and the rows; the count's look in the tree, the sums and `Also commented`; the notice for an unreadable log; the words of the changed-document message; no asset button; a link under a comment is followed and the marker opens the thread; the draft of a comment is dropped by Escape or another mark, as on tickets. Undo cost: low. Source: my call

## Left out
Back with a draft; a list of all comments of a project in the UI; folder pages show no counts. The web UI places comments in the main checkout only, as it shows documents.

## Checked
`just check`, `cargo test --features embeddings`, `just e2e`, `just e2e-release` (and the docs specs against the release binary), the perf leg: green. `scripts/e2e-loop.sh` not run: sync and mirror are untouched. Screenshots light, dark and phone looked at. Not tried on a real phone's own selection handles.
