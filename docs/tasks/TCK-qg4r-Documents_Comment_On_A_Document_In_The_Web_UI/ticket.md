---
id: TCK-qg4r

title: 'Documents: comment on a document in the web UI'

status: done
closed: 2026-11-25T02:30:55Z
status_changed: 2026-11-25T02:30:55Z

theme: web-ui

release:

created: 2026-11-24T21:40:02Z

blocks: [TCK-07hr]

related: []

parent: TCK-z6jt

rank:
---

# Description

## What

Comment on a span of a rendered document in the web UI, as on a ticket's description: select, comment, see the highlights, close, reopen, edit and remove.

## Notes

- `CommentableDoc.svelte` takes a ticket id and target; it must work for a document path too.
- A comment whose quote is no longer found shows as drifted, as today, never hidden.
- The tree shows how many open comments each file has.
- No new anchor code in the SPA: `lib/markdown/anchor.ts` is reused.

- A closed comment shows the agent's optional note (q-agpq1za on TCK-2gjd). No replies.
