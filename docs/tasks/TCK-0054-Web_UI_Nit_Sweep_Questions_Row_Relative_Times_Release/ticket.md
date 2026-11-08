---
id: TCK-0054
title: 'Web UI nit sweep — questions row, relative times, release labels, find placeholder'
status: done
theme: web-ui
release:
created: 2026-08-28T09:14:20Z
modified: 2026-08-28T13:06:14Z
closed: 2026-08-28T13:06:14Z
status_changed: 2026-08-28T13:06:14Z
history:
- todo@2026-08-28T09:14:20Z
- done@2026-08-28T13:06:14Z
revision: ca460d904979e475
blocks: []
related: []
parent:
---

# Description

Small audit items in one pass (audit F7 + nits):
- Questions inbox: the whole row body should toggle expansion (today only the ~14px arrow button does); relative times in question headers instead of absolute "2026-08-27 10:49".
- Release displays as raw "3" (sidebar input, board filter options) — render as "R3".
- Find placeholder is engineer-facing and truncates ("filter titles — 3+ char:"); replace with "Filter titles…" plus a kbd "/" hint.
