---
id: TCK-y6yk
was: TCK-0068

title: Human-approval gate dependencies

status: idea
closed:
status_changed: 2026-10-29T21:21:30Z

theme: comments-questions

release:

created: 2026-08-28T09:14:54Z

blocks: []

related: [TCK-6n4p, TCK-p727]

parent:

rank: 5275648
---

# Description

Agents need a hard stop until a human clicks (beads' human-approval gate deps, agent-kanban's decision prompts; SYNTHESIS #21).

**Add**: a blocked-by flavor (`external`/`human`) that only an explicit UI/CLI action unblocks — reusing the questions approve UX; the gate renders distinctly on cards ("waiting on you"). Flavor naming + semantics: open a question in docs/QUESTIONS.md first.
