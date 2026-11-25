## Cause (the app, two bugs; the test is right)

1. A comment's thread panel (`CommentableDoc.svelte`) has
   `data-comment-id={threadRow.id}`. A refetch brings the row in a new object.
   Bits UI's popover layer reads its content's rest props when its focus scope
   asks whether it is enabled, so a changed prop mounts the scope again: it
   first gives the focus back to where it was, then, a frame later, focuses the
   panel's first button, "dismiss". The test's own upload causes such a
   refetch. Under load it lands inside the next steps: the filter's text goes
   into the comment, or Enter dismisses the thread and the edit is lost.
2. A placeholder replaced while its textarea has no focus used
   `setRangeText(…, "preserve")`: a caret at the placeholder's end became a
   selection of the whole reference, and the next inserted asset used it as
   its label (`[\[a\](…)](…)`).

## Change

- `data-comment-id` reads a `$derived` string, so a refetch that brings the
  same thread changes no prop of the panel.
- `replaceInDraft` (`lib/textInsert.ts`) moves the caret the same way with and
  without the focus.

## Tests

- `e2e/comments.spec.ts` (l): an edit in a thread keeps the focus and the caret
  over two live events. No load needed.
- `tests/textInsert.test.ts`: the caret stays a caret when the reference lands
  while the focus is elsewhere.
- `e2e/asset-embeds.spec.ts` unchanged: no retry, sleep or longer timeout.
