---
id: TCK-0053
title: Invalidate project counts on task create
status: todo
theme: web-ui
release:
priority: urgent
created: 2026-08-28T09:14:20Z
modified: 2026-08-28T09:14:21Z
closed:
revision: 95134a7994a197c8
blocks: []
related: []
---

# Description

Creating a ticket leaves the project switcher stale ("KITE · 15" while the board shows 16): SSE invalidation covers project-scoped queries but not the registry/health queries feeding ProjectSwitcher counts (audit F9). Nav question badge updates fine — the switcher is the odd one out.

**Fix**: on task-create/delete events, invalidate/refetch /api/health and /api/projects query caches.
