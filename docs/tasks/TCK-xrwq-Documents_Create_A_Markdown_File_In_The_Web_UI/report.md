## Result
A markdown document is created from the Docs pages: "New document" (a + beside the tree's filter, a link on a folder page, Cmd+K), a folder, a name, the document editor. The first save makes the file (`POST /docs/file`), with the folders it needs; nothing is on disk before. `docs::create` is the one place that decides where and makes it. A refusal says why, keeps the draft and leaves nothing behind. No git command that changes the repository. SPEC 0.9.81. No CLI, storage, log or golden change.

## Decisions
### Where a document may be
Where git would list it and `[docs] exclude` does not hide it. Refused (422, with the reason): outside the project, odd names, reserved places in any case, ignored paths (tracked ones too), any symlinked folder (git lists nothing behind one), a nested repository or submodule, a folder that is there in another case. Taken: 409 `document_exists`. An ignored file that is there and one that is not get the same answer. Undo cost: low. Source: ticket (the rules), my call (the details)

### Names
A trailing dot, a space at either end, control characters, over 255 or 1024 bytes are refused; a leading dot is fine. Characters only Windows refuses are not. Undo cost: low. Source: my call

### Nothing replaced, nothing left
Temp file, second look at the folders and ignore rules, a rename that never replaces, then a read by the path rule; what git does not list after all is taken away again, only if it is still ours. Undo cost: low. Source: ticket, my call (the last step)

### Created by the first save
Text, folder and name are one draft per project. `.md` is added when there is no markdown ending. An empty text cannot be saved from the page. The address is `?new` on the folder and is replaced after the save. Undo cost: low. Source: my call

### Agent instruction files
Created like any other document. Undo cost: low. Source: ticket, q-j4a3spb

### What it looks like
A + button beside the filter (28 px, 40 on the phone), an accent link in the folder's head, two monospace fields side by side (stacked on the phone), the resulting path or the refusal in danger ink under them, the kept-draft note, the words. The preview has no line about comments. Undo cost: low. Source: my call

## Left out
Rename, delete. A server killed during a create may leave empty folders, the `.ticket-doc-*.tmp` file (no document), or a name in another Unicode form. Between the second look and the rename (microseconds) a swapped folder is caught only afterwards, and the file taken away. With `core.ignorecase=false` set by hand on a case-blind disk, an answer can tell that an ignored file exists in another case. The stderr line of `serve` is unchanged: "can read and change … the markdown files" covers it.

## Checked
`just check`, `cargo test --features embeddings`, `just e2e`, `just e2e-release` (and the new desktop spec against the release binary): green. Every protection in `docs::create` was taken out once and failed a test, except the `!*` rule of the scratch repository that tries `exclude`. Screenshots light, dark and phone looked at. Not run: the perf leg, `scripts/e2e-loop.sh` (nothing they cover changed); no real phone.
