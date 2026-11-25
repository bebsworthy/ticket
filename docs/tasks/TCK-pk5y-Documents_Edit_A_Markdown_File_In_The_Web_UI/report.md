## Result
A markdown document is edited and saved in the web UI, with the ticket editor's source, preview, draft and stale flow (`SourceEditor`, `EditorActions`, `StaleNotice`, `EditorPane` now serve both). `PUT /docs/file` takes the hash of the loaded bytes; a file changed since is refused (409), the draft stays. The write is temp file, fsync, rename, one at a time, with the file's mode; BOM, line endings and a missing final newline stay (`doc_text::replace`). No git commit. The risk of editable agent instruction files is in SPEC §7, README and the `allowed_hosts` warning of `serve`. SPEC 0.9.80. No CLI, storage, log or golden change.

## Decisions
### What can be written
What can be read and is markdown, excluded documents too. Refused (422): read-only, a second hard link, over 1 MiB before or after, not UTF-8, a link to a file that is not markdown. A link to a visible markdown file is written through. The same text writes nothing. Not kept: xattrs, ACLs, creation time, a foreign owner or group. Undo cost: low. Source: ticket (limits), my call (the rest)

### Mixed line endings
An unchanged line keeps its own ending, a replaced line takes the old one's, a new line the one above (the first: below). Undo cost: low. Source: my call

### A file replaced while it is read
The path rule answered 404 when a save renamed a new file in between its check and its open. It now looks again, up to 10 times, under the same check. Undo cost: low. Source: my call (found by a flaky test)

### Other tabs
No SSE event for a save; they follow by the 5 s poll. Undo cost: low. Source: my call

### A draft remembers its base
Restored after the file changed, it is stale at once. Undo cost: low. Source: my call

### Agent instruction files
Edited like any other document. Undo cost: low. Source: q-j4a3spb

### What the ticket UI does not settle
Edit button in the row above the document, with the reason when refused; none on a folder's README; a sticky Save bar on narrow pages; dense documents without preview; a delayed preview over 40,000 characters; comments read-only in the preview; the words of notices and leave questions; `e` and Cmd+S in the shortcut sheet. Undo cost: low. Source: my call

## Left out
Create (TCK-xrwq), rename, delete. Another program can still write between the last look and the rename. A killed server may leave a `.ticket-doc-*.tmp` file, which is no document. Back is not guarded, as on tickets.

## Checked
`just check`, `cargo test --features embeddings`, `just e2e`, `just e2e-release` (and the docs specs against the release binary): green. Taking out the lock, the last look, the first check or the mode each fails its test. The identity check in `take` has no test of its own. Screenshots light, dark and phone looked at. Not run: the perf leg and `scripts/e2e-loop.sh` (nothing they cover changed); no real phone.
