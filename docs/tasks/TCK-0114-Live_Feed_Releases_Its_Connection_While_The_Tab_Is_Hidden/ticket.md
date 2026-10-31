---
id: TCK-0114
title: Live feed releases its connection while the tab is hidden
status: done
theme:
release:
created: 2026-10-31T05:59:52Z
modified: 2026-10-31T06:05:11Z
closed: 2026-10-31T06:05:11Z
status_changed: 2026-10-31T06:05:11Z
revision: e97606cf6cb28231
blocks: []
related: []
---

# Description

Browsers cap HTTP/1.1 at 6 connections per host, shared across tabs. Every SPA tab holds one long-lived `GET /api/events` stream, so about 6 open ticket tabs use up the pool and every other request (page loads, `/api/tasks`) stalls until a tab closes.

Fix: `ProjectFeed` releases its stream while `document.hidden` and reconnects with `Last-Event-ID` when the tab is visible again (the server's 1000-entry replay ring catches it up; an older id gets `gap` → refetch visible). A tab opened in the background doesn't connect until shown, and refetches visible data on its first `hello`. No fallback polling while hidden.

Also fixes a latent bug: an aborted stream (project switch) went through the failure path (paused banner + retry), because the catch checked `this.aborted` instead of whether that connection's own controller was aborted.

Out of scope: sharing one stream across tabs (Web Locks + BroadcastChannel) — only needed with more than about 5 ticket tabs *visible* at once.
