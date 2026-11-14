---
id: TCK-q7v7
was: TCK-0113

title: Board filter matches partial ticket numbers

status: done
closed: 2026-10-29T23:21:45Z
status_changed: 2026-10-29T23:21:45Z

theme: web-ui

release:

created: 2026-10-29T23:08:52Z

blocks: []

related: []

parent:

rank:
---

# Description

The board/list find field matches titles only. Also match ticket ids: digits (optional leading `#`) found in the id number (`91`, `#0091` find TCK-sydn), and `PREFIX-digits` as an id prefix (`tck-009`). A bare prefix (`tck`) does not match by id. Same rule client-side (< 3 chars) and on `GET /api/tasks?q=` (server-side, 3+ chars).
