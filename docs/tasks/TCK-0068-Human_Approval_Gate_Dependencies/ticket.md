---
id: TCK-0068
title: Human-approval gate dependencies
status: idea
theme: comments-questions
release:
created: 2026-08-28T09:14:54Z
modified: 2026-10-29T21:21:32Z
closed:
status_changed: 2026-10-29T21:21:30Z
history:
- backlog@2026-08-28T09:14:54Z
- idea@2026-10-29T21:21:30Z
revision: 75f31a1f472ea0df
blocks: []
related: [TCK-0065]
parent:
---

# Description

Agents need a hard stop until a human clicks (beads' human-approval gate deps, agent-kanban's decision prompts; SYNTHESIS #21).

**Add**: a blocked-by flavor (`external`/`human`) that only an explicit UI/CLI action unblocks — reusing the questions approve UX; the gate renders distinctly on cards ("waiting on you"). Flavor naming + semantics: open a question in docs/QUESTIONS.md first.
