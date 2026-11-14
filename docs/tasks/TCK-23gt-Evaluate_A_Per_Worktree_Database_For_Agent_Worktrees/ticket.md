---
id: TCK-23gt
was: TCK-0139

title: Evaluate a per-worktree database for agent worktrees

status: done
closed: 2026-11-14T06:02:24Z
status_changed: 2026-11-14T06:02:24Z

theme: mirror-sync

release:

created: 2026-11-13T16:17:45Z

blocks: []

related: [TCK-7ev9, TCK-f1th, TCK-gchx, TCK-h33c, TCK-stcf]

parent: TCK-cnj4

rank:
---

# Description

Agent worktrees use the main checkout's database and write the mirror into the main checkout (TCK-5j2x redirect). Their ticket changes therefore pile up uncommitted in the human's tree and never ride the agent's branch. TCK-f1th kept the redirect (option A) and recommended evaluating option C once the layout tickets land.

Evaluate making a per-worktree database the default (`TICKET_WORKTREE=local` today): each worktree behaves like a clone, ticket changes ride the branch and merge back, and TCK-7mwg imports them as an `advance`.

Deliverable: an ADR with a go/no-go and, on go, a spec for the switch.
