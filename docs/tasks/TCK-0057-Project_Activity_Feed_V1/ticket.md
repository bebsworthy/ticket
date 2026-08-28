---
id: TCK-0057
title: Project activity feed v1
status: backlog
theme: core
release:
priority: high
created: 2026-08-28T09:14:37Z
modified: 2026-08-28T17:07:49Z
closed:
revision: 54fcfbd25ca86404
blocks: []
related: [TCK-0066]
---

# Description

SSE updates are live-only — nothing persists what changed, so "what happened while I was away" is unanswerable and agent presence (later) has no substrate (audit F11; SYNTHESIS J8).

**Add**: persist mutations (already flowing through the per-project EventHub) into an append-only events table (schema bump, append-only migration), a project Activity view (what/when/kind, filter), and an unread dot per ticket since last visit. Agent-run events ride the same table later (SYNTHESIS #19).
