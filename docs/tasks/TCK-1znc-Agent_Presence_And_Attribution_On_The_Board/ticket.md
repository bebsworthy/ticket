---
id: TCK-1znc
was: TCK-0066

title: Agent presence and attribution on the board

status: canceled
closed: 2026-11-24T04:23:53Z
status_changed: 2026-11-24T04:23:53Z

theme: agent-integration

release:

created: 2026-08-28T09:14:54Z

blocks: []

related: [TCK-6whs, TCK-9trw]

parent:

rank:
---

# Description

The UI cannot show that an agent is working right now (audit F11) — every agent-kanban competitor treats the activity stream as the board's heartbeat.

**Add** (builds on the TCK-9trw events table): agents declare runs (`ticket task <ID> start --agent <name>`); card face shows "agent name · since 14:02"; Activity view filters by agent; stale runs auto-age (KanBots' auto-offline). Plain string attribution — no crypto; agent-kanban's Ed25519 identity is over-engineering for a single-user local tool.

## Closed in the backlog review, 2026-11-24
Merged into TCK-6whs: agent identity and the assignee badge shipped; the "since" and stale display moved there.
