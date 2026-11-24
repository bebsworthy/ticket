---
id: TCK-ft9h

title: 'Pairwise ranking — order the backlog by answering "A or B?"'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: core

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-e19a]

parent:

rank: 6438912
---

# Description

## Why

`priority` was removed; `card_rank` holds order but ordering a long backlog by dragging is tedious and unreliable past a screenful. Pairwise comparison is the easiest judgement a human can make, and it can be asked asynchronously — even by an agent through the questions loop.

## Source

ppm-lite design handoff `~/wip/ppm-lite/designs/claudedesign-prioritization/` — `project/prioritize/view-pairwise.jsx` (Elo, K=28, pairs chosen among close ratings, live top 10, confidence bar toward ~n·log₂n comparisons), `project/Bucket Assignment.html` ("Elo orders, the human draws the lines" — cut lines on a histogram), and the follow-ups in `chats/chat1.md`: binary insertion of a new item in ~log₂N comparisons, calibration anchors, provisional `~` ratings.

## Rough implementation in ticket

- A comparison session over a scope (a status column, a theme): the SPA shows two cards side by side (←/→ pick, `=` tie, undo); the CLI could offer `ticket rank` with a terminal prompt.
- Result writes `card_rank` within the column — no new user-visible field. A rating may be stored DB-only to resume sessions.
- New ticket placement: binary insertion against the already-ranked column (~7 comparisons for 120 tickets).
- Agent path: an agent that just filed a ticket asks the human "is X more important than Y?" as a question with two suggestions, a few times, to place it.

## Benefits

- **Human:** a defensible order for the backlog in a few minutes of easy decisions; no priority field to maintain.
- **Agent:** `next` and `ready` pick from an order the human actually stands behind.
