---
id: TCK-0113
title: Board filter matches partial ticket numbers
status: done
theme: web-ui
release:
created: 2026-10-29T23:08:52Z
modified: 2026-10-29T23:21:45Z
closed: 2026-10-29T23:21:45Z
status_changed: 2026-10-29T23:21:45Z
revision: 3e3123fca8b353ec
blocks: []
related: []
---

# Description

The board/list find field matches titles only. Also match ticket ids: digits (optional leading `#`) found in the id number (`91`, `#0091` find TCK-0091), and `PREFIX-digits` as an id prefix (`tck-009`). A bare prefix (`tck`) does not match by id. Same rule client-side (< 3 chars) and on `GET /api/tasks?q=` (server-side, 3+ chars).
