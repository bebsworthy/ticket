---
id: TCK-9trw
was: TCK-0057

title: Project activity feed v1

status: done
closed: 2026-11-25T20:39:44Z
status_changed: 2026-11-25T20:39:44Z

theme: core

release:

created: 2026-08-28T09:14:37Z

blocks: []

related: [TCK-1s8b, TCK-1znc, TCK-a1hx, TCK-sscm, TCK-tawn, TCK-y734]

parent:

rank:
---

# Description

SSE updates are live-only — nothing persists what changed, so "what happened while I was away" is unanswerable and agent presence (later) has no substrate (audit F11; SYNTHESIS J8).

**Add**: persist mutations (already flowing through the per-project EventHub) into an append-only events table (schema bump, append-only migration), a project Activity view (what/when/kind, filter), and an unread dot per ticket since last visit. Agent-run events ride the same table later (SYNTHESIS #19).
