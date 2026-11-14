---
id: TCK-1hys

title: 'Questions v2 — context-rich questions the human can actually decide'

status: backlog
closed:
status_changed: 2026-11-14T18:43:27Z

theme: comments-questions

release:

created: 2026-11-14T18:43:27Z

blocks: []

related: []

parent:

rank: 606208
---

# Description

Questions are ticket's most original feature; lean into it. Today the human often can't decide from a question alone: the inbox shows only the ticket title, the question is one string, suggestions are terse `{text}` one-liners that explain nothing, and the only way to ask for more is a free answer or taking it back to the agent in chat. The format is the cause: JSON-on-stdin with markdown inside it is painful to produce (shell + JSON + code-fence + mermaid escaping), and the skill's only example is `"Use A or B?"`.

## Decisions (2026-11-14, with the user)
- **Input:** markdown via a quoted heredoc. `#` = a question (one line, shown in lists), body until the first `##` = context, `##` = an option (`(recommended)` suffix = the flag), the option body is free markdown (no structural sub-sections — tradeoffs, tables, diagrams are the agent's call), optional front matter (`default`, `blocking`). Several `#` = several questions in one call. JSONL stays accepted (leading `{`).
- **Rich content:** markdown, mermaid and images everywhere markdown renders; local image paths upload as ticket assets.
- **Missing context → warn only**, never refuse.
- **Clarify = a flag** on an open question with an optional human note ("clarify why this and that"), not a new status. The agent answers it by editing the question in place (TCK-sydn) and the flag clears.
- **No pros/cons structure:** an option is a title + free markdown. A pros/cons list or table is ordinary markdown the agent may write; nothing parses or lays it out specially.
- **UI:** keep the full-page questions list; add a full-page single-question view with quick prev/next.

## Children
Model → input format → skill nudges; rendering; UI; clarify loop. TCK-h33c (questions.md git conflicts) must land before the model change.
