---
id: TCK-97av

title: 'Rich question model — context, option detail, pros/cons, recommended, default, blocking'

status: backlog
closed:
status_changed: 2026-11-14T18:43:50Z

theme: comments-questions

release:

created: 2026-11-14T18:43:50Z

blocks: [TCK-6cbv, TCK-7v8m, TCK-vhsa]

related: []

parent: TCK-1hys

rank: 1212416
---

# Description

Extend the stored question (SPEC §4.3) additively:
- question: `context` (markdown), `default` (option index or null — what the agent does if unanswered), `blocking` (bool, default false).
- each suggestion: `title` (today's `text`, one line), `detail` (free markdown — no pros/cons fields; any structure is plain markdown), `recommended` (at most one per question).
Carried by the question events in `discussion.jsonl` (new event fields; the fold ignores unknown fields on old binaries — verify), rendered in the generated `questions.md`, the JSON views and `question list` markdown. Old questions render unchanged.

Contract: SPEC §4.3/§5.2, goldens + `MD_FMT_VERSION`, schema bump if columns are needed. Blocked by TCK-h33c (questions.md must stop conflicting before it grows).
