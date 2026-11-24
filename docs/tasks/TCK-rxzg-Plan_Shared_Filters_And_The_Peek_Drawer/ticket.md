---
id: TCK-rxzg

title: 'Plan: shared filters and the peek drawer'

status: todo
closed:
status_changed: 2026-11-24T03:33:56Z

theme: web-ui

release:

created: 2026-11-24T03:33:56Z

blocks: []

related: []

parent: TCK-a1hx

rank: 131072
---

# Description

Part 2 of TCK-a1hx. Plan joins the shared filter row and opens tickets in the peek drawer like the other views.

- Filters **hide** tickets that don't match (q-4hf271d). A stream with none left disappears; the unplanned list is filtered too.
- Order, progress, states and chips still describe the whole plan, and a stream says how many of its tickets are hidden, and when its next one is.
- A plain click opens the peek drawer; modified clicks keep opening the ticket page in a tab.
