---
id: TCK-0139
title: Evaluate a per-worktree database for agent worktrees
status: done
theme: mirror-sync
release:
created: 2026-11-13T16:17:45Z
modified: 2026-11-14T06:02:24Z
closed: 2026-11-14T06:02:24Z
status_changed: 2026-11-14T06:02:24Z
history:
- backlog@2026-11-13T16:17:45Z
- doing@2026-11-14T05:35:56Z
- done@2026-11-14T06:02:24Z
revision: 72cc401b1962d823
blocks: []
related: [TCK-0136, TCK-0142, TCK-0143, TCK-0144, TCK-0145]
parent: TCK-0127
---

# Description

Agent worktrees use the main checkout's database and write the mirror into the main checkout (TCK-0104 redirect). Their ticket changes therefore pile up uncommitted in the human's tree and never ride the agent's branch. TCK-0136 kept the redirect (option A) and recommended evaluating option C once the layout tickets land.

Evaluate making a per-worktree database the default (`TICKET_WORKTREE=local` today): each worktree behaves like a clone, ticket changes ride the branch and merge back, and TCK-0134 imports them as an `advance`.

Deliverable: an ADR with a go/no-go and, on go, a spec for the switch.
