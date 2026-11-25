---
id: TCK-dnp8

title: 'Comment or selection to a child ticket, with provenance'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: comments-questions

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-07hr, TCK-gn5g]

parent:

rank: 6367914
---

# Description

## Why

Review comments and discussion often contain follow-up work ("we should also handle X"). Turning that into a ticket is manual today and loses the link back to where it was said.

## Source

ppm-lite IDEA-104 Comment-to-Action Extraction (`~/wip/ppm-lite/ideas/IDEA-104-comment-to-action-extraction.md`) — "Create action" on a comment or a text selection makes a draft child issue with author, timestamp and a link back, plus extraction history so it isn't created twice.

## Rough implementation in ticket

- SPA: on an anchored comment (or a selection in a document, next to "Comment"), a "New ticket from this" action opening the composer with title prefilled from the selection, `parent` = current ticket, and a description line citing the source (`From TCK-xxxx comment c-…`).
- The source comment gets a reply/marker naming the new ticket, so a second extraction shows "already extracted".
- CLI: `ticket task <ID> comment <CID> extract` for agents doing review passes.

## Benefits

- **Human:** follow-ups captured in one click while reviewing.
- **Agent:** review findings become tracked work with traceability back to the conversation.
