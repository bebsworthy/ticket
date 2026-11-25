Edit a markdown document of the project in the web UI and save it to the working tree. No git, no commit, no rename, no delete, no create (TCK-xrwq).

## Core: `docs::write(root, task_dir, path, base, content)`

Built on the path rule of `docs::read`: every refusal of the rule is the same 404. Then, 422 `invalid` unless the file is a document one can edit:

| File | What a save does |
|---|---|
| not `.md`/`.markdown` (any case) | refused |
| `[docs] exclude` hides it | saved: exclude is not access control |
| a symlink to a visible markdown file | written through: the target is replaced, the link stays |
| a symlink to a visible file that is not markdown | refused |
| a symlink out of the project, into the task dir, `.ticket/`, `.git` or to an ignored file | 404, as reading |
| more than one hard link | refused: the replacement would cut the other names off |
| read-only (no write bit, or it cannot be opened for writing) | refused |
| over 1 MiB, or the new bytes would be | refused |
| not UTF-8 | refused |

- **Compare and swap.** `base` is the `hash` of the raw bytes that were loaded. Another hash on disk is 409 `conflict`, `details {reason: "document_changed", path, hash}`, the answer of a comment add. Looked at when the file is read, and again right before the rename: the place, the kind of file and the bytes. One process-wide lock covers that last look and the rename, nothing else. An outside writer can still get in between the last look and the rename (microseconds).
- **Atomic.** `.ticket-doc-*.tmp` in the target's folder, fsync, mode copied, rename, fsync of the folder. Removed on every failure; a kill leaves it, and it is no document. Lost, as with any editor that replaces the file: xattrs, ACLs, the creation time, and the owner and group when they are not the server's.
- **Bytes.** The client edits the canonical text (LF, no BOM, one final newline). Kept from the file: the BOM, whether it ends in a newline and the blank lines after that, and the line endings. A line that is unchanged (a line diff) keeps its own; a changed line keeps the one of the line it replaces; a new line takes that of the line above it, the first line that of the line it was put before. A file without any ending: LF. An unchanged text writes nothing (not even the time).
- `docs::read` says in `edit_refused` why a file cannot be edited, so that no page offers an Edit that fails.

## Wire

`PUT …/docs/file` `{path, hash, content}` → what `GET …/docs/file` answers, after the save. `GET …/docs/file` gains `edit_refused` next to `content`. Under the same request guard as every write. No project mutex.

## UI

- A document page has Edit (and `e`). The editor is the ticket's: source and preview, Save (⌘S) · Revert · Done, the unsaved mark, the stale notice, a draft in localStorage. A folder's README is edited on its own page. No asset button. A document shown as source (dense) has no preview.
- A draft remembers the hash it was based on: one found again after the file moved on is stale at once.
- The 5 s refresh: a clean editor takes the new text; a dirty one keeps its own, and says that the document changed. A save while stale is the overwrite; Reload fetches first. A file that is gone or unreadable keeps the editor and the draft.
- A save while typing goes on saves what was sent; the rest stays unsaved.
- Comments: none can be written in an edit session, highlights are off while there are unsaved edits; Edit with a comment being written asks first. Leaving asks about the comment, the edits or both.
- After a save the page and list are fetched; other tabs follow with their 5 s refresh (no event).

## Docs

SPEC §7 (Documents, request boundary), README next to `allowed_hosts`, the stderr line of `serve`: whoever reaches the server can change the files agents follow (q-j4a3spb).

## Tests

Engine: the table above, stale, two saves at once, mode, temp files, git untouched. Unit: the bytes, property style. Server: route, errors, guard. SPA: pane, page. e2e: a save on a CRLF file, change on disk while editing, guard, comment re-anchored and drifted, phone.
