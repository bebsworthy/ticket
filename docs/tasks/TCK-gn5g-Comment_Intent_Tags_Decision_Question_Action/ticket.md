---
id: TCK-gn5g

title: 'Comment intent tags — decision, question, action'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: comments-questions

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-1re7, TCK-dnp8]

parent:

rank: 6651904
---

# Description

## Why

Decisions made in comment threads get lost in scrollback; later agents re-litigate them. Marking a comment as a Decision (or Action) makes it findable and lets the brief surface "decisions taken".

## Source

ppm-lite IDEA-039 Comment Decision Chips and Filters (`~/wip/ppm-lite/ideas/IDEA-039-comment-decision-chips-and-filters.md`) — tag Decision / Question / Action, filter by tag, resolve questions and actions; stored as metadata with a body-prefix fallback.

## Rough implementation in ticket

- An optional `kind` on comments (`note` default, `decision`, `action`), set in the comment JSONL or by a `Decision:` body prefix; mirrored with the comment.
- `task <ID>` and the brief list decisions in their own section; the SPA comments tab filters by kind and shows a chip.
- Questions stay the human-answer loop; this is for agent ↔ agent and human notes.

## Benefits

- **Agent:** "decisions on this ticket" is a quick read before resuming work; less re-arguing settled points.
- **Human:** can scan what was decided without reading whole threads.


## Overlap (2026-11-24)
TCK-1re7 gives each ticket a report with a Decisions section, so the `decision` tag is mostly redundant. `action` is not covered.
