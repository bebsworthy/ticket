---
id: TCK-0027
title: 'Q&A panel'
status: done
theme: web-ui
release: 3
created: 2026-08-24T18:00:00Z
modified: 2026-08-26T05:47:53Z
closed: 2026-08-26T05:47:53Z
status_changed: 2026-08-26T05:47:53Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-26T05:47:53Z
revision: 59b9bba21ebf35c0
blocks: []
related: []
parent:
---

# Description

The human's answering surface for the agent's questions — the concept's
centerpiece loop: agents ask via `question add`, humans approve suggestions or
write free answers here, agents read `question list --status answered` and
resolve. Per SPEC §4.3: open → answered (approve or answer) → resolved
(agent-side). Ticket-scoped tab plus a project-wide "open questions" inbox.

## Scope

- Ticket tab: questions grouped by status; approve buttons per suggestion
  (multi-approve allowed); free-answer composer; resolved collapsed.
- Project inbox route (`/:code/q`): all open/answered questions across tickets,
  sorted oldest-first, linking to tickets.
- Guard railings mirrored from CLI: `resolve` action present but marked
  "agent action" (available for the human to force-close a stale answered
  question).

## Acceptance

- Approve suggestion → status `answered` immediately (SSE-live everywhere);
  approve buttons show ✓ state; second approval allowed.
- Free answer overwrites previous answer slot (v1 semantics) with a lightweight
  confirm when one exists.
- Inbox lists with ticket links + ages; empty state teaches the loop
  ("Questions appear here when your agent runs `ticket task … question add`").
- `question list --status answered` in CLI reflects web actions immediately
  (same DB — trivially true, but tested in the e2e loop test).
