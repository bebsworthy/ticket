---
id: TCK-kj3z
was: TCK-0053

title: Invalidate project counts on task create

status: done
closed: 2026-08-28T12:31:59Z
status_changed: 2026-08-28T12:31:59Z

theme: web-ui

release:

created: 2026-08-28T09:14:20Z

blocks: []

related: []

parent:

rank:
---

# Description

Creating a ticket leaves the project switcher stale ("KITE · 15" while the board shows 16): SSE invalidation covers project-scoped queries but not the registry/health queries feeding ProjectSwitcher counts (audit F9). Nav question badge updates fine — the switcher is the odd one out.

**Fix**: on task-create/delete events, invalidate/refetch /api/health and /api/projects query caches.
