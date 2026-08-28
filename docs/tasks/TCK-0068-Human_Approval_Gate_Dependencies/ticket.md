---
id: TCK-0068
title: Human-approval gate dependencies
status: backlog
theme: comments-questions
release:
priority: medium
created: 2026-08-28T09:14:54Z
modified: 2026-08-28T09:14:55Z
closed:
revision: 80932b5ba130943d
blocks: []
related: [TCK-0065]
---

# Description

Agents need a hard stop until a human clicks (beads' human-approval gate deps, agent-kanban's decision prompts; SYNTHESIS #21).

**Add**: a blocked-by flavor (`external`/`human`) that only an explicit UI/CLI action unblocks — reusing the questions approve UX; the gate renders distinctly on cards ("waiting on you"). Flavor naming + semantics: open a question in docs/QUESTIONS.md first.
