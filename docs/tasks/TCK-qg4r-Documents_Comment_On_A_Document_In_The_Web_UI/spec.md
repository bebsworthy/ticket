## Server

`GET …/docs` gains `comments: {<path>: <open count>}`, always there, from `open_counts`. The paths are those of the log: some are not in `files` (the file is gone, or excluded). When the log cannot be read, `comments` is `{}` and `comments_error` is the message; the list itself is answered as before.

`GET …/docs/file` of a markdown path gains `comments: [row]`: every comment of that path that is not removed, open and closed, located in exactly the bytes of this answer, in the order of `list_at`. With an unreadable log `comments` is `[]` and `comments_error` is there. Also for markdown without `content`. Not for other files. `content` becomes the canonical text (LF, no BOM, one final newline): what positions are in. `hash` stays the one of the raw bytes.

`GET …/docs/comments` (optional `path`): `{rows, total, shown}`, open and closed, not removed. Unreadable log: 409 `conflict`. A path with no comments that is no document: 404, as `docs/file`.

`POST …/docs/comments` `{path, hash, from, to, text}`: the document is read outside the project's mutex; if the hash of its bytes is not `hash`, 409 `conflict` with `{reason: "document_changed", path, hash: <current>}` and nothing is written. Else `add_with` under the mutex. Answer: the located row. `PATCH …/docs/comments/{cid}`: exactly one of `{text}` and `{status: "open"|"closed"}`. `DELETE …/docs/comments/{cid}`: no body; the row with `deleted_at`. Closing from the UI has no note. Guard, size limits, strict bodies and actor as the ticket comment routes.

SSE: an event `doc_comment`, kind `changed`, no id, from the watcher: each tick looks at the log's file (size, mtime, inode). It is the one source, also for the server's own writes. It does not depend on the database or the mirror lock.

## UI

- `CommentableDoc` takes a *subject*: where its comments come from and go to. Ticket pages pass a ticket's, unchanged; a document has its own. Leaves, anchors and overlays are the existing code.
- A document page: the rendered document is commentable; a bar above it, once it has comments, with the open count chip and the Comments filter. The thread shows the note a comment was closed with. No asset picker (a document has no ticket to attach to).
- The source view of a document with very large tables is commentable: one leaf per source line.
- A path that has comments but no readable text (file gone, over 1 MiB, not UTF-8): the page says so and lists its comments; close, reopen, edit and remove work, commenting does not.
- The tree: the open count per file, the sum on a closed folder; below the tree, the paths with open comments that are not in it.
- Unreadable log: a notice above the document; the document is shown, commenting is off.

### A document that changes

- The composer remembers the hash its span was selected in. A new text under an open composer: while the text up to the end of the span's last line is unchanged, the span is the same place and a save takes the new hash; else it says the document changed and asks to select again; Save is off, the draft stays. Selecting again moves the draft to the new span. A 409 `document_changed` does the same after reading the file again.
- The 5 s refresh and an event keep a selection, an open composer, an open thread and an edit. A file that goes missing under a draft does not take the draft away.
- Leaving the page or the file with an unsaved draft asks, as on a ticket; following a `#fragment` inside the document does not.

## Tests

- Rust: the routes (shape, refusals, stale hash, CRLF and BOM, unreadable log, no write on refusal), the guard, the error table, the event for a CLI close and for a UI write, also with the database untouched.
- Unit: anchors selected across front matter, HTML comments, anchor tags, `<br>`, footnotes, and in the source view; the subject; stale logic; tree counts; feed invalidation.
- e2e: the whole flow, phone, CLI close live, stale add, drifted, missing file, draft kept on refresh and asked for on leave.
