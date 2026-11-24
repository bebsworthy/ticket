## Scope

A ticket id of the page's project, written in rendered markdown, becomes a chip: status dot, title on hover, click to open, a small menu to link. Out of scope, left for later tickets: the "mentioned in" list on the target (backlinks), and `#` autocomplete in the editor.

Drift found: TCK-paa6 already links ids, but only in the question panel (`linkifyIds`), without knowing whether the ticket exists, and never in the description or the spec (its text split would have broken the comment anchors). This replaces it.

## What is a reference

- `<CODE>-<hash>` or `<CODE>-<number>` (a legacy alias), code and case as written, standing alone as a word. Not inside code spans, code blocks, links, raw HTML, or a path, file name or URL (`docs/tasks/TCK-k3v9-Title`, `TCK-k3v9.md`, `host/t/TCK-k3v9`). `TCK-a/TCK-b` is two references.
- An id that names no ticket, another project's id, and the ticket's own id stay plain text.
- A deleted ticket's chip is struck through; it opens, and offers no link menu.

## Where

Description, spec and the editor preview; comments (tab and thread); questions (title, context, options, answers, notes) on the ticket, the question page, the inbox panel and its answered rows; all of it in the peek drawer too. Not where the text is itself a control (the inbox rows) and not in the asset viewer.

## Contract

- `GET /api/projects/{CODE}/refs?id=A&id=B…` → `{rows: [{ref, id, title, status, deleted}]}`: `ref` as asked, `id` canonical; ids that name nothing are left out. Read only, API only (no CLI change).
- The web UI asks once for everything a page shows (one request per project, coalesced), again when new ids appear or a `task` event arrives. A changed title or status updates the chips in place.
- Click: in a drawer, or on a page with one, the drawer shows the ticket; on the ticket page the router goes there. A modified click is the browser's.
- Menu (a button on the chip; a bottom sheet on a phone): Related, Blocks, Blocked by, Parent, through `POST …/links`, for the ticket the text belongs to. What is already linked is ticked and disabled; a child cannot become the parent. The menu stays open after a link and shows it, with the cycle warning or the parent notes, or the refusal. A deleted host ticket has no menu.
- The chip adds no text node: the text, the comment anchors, selection and copied text are the same with and without it.

## Tests

- Server: canonical, legacy, deleted, unknown, other case, errors table.
- Unit: the pattern and what it skips; leaves before and after (same text, same anchors); an anchored comment across, inside and around a chip; one request for many texts; in-place update.
- e2e: click on page and in a drawer; hover title; menu link + already linked + cycle; keyboard; phone; commenting across a chip; copied text; unknown, self, code, deleted.
