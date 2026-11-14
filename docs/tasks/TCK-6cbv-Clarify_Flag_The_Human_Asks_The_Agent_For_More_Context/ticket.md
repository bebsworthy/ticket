---
id: TCK-6cbv

title: 'Clarify flag — the human asks the agent for more context'

status: backlog
closed:
status_changed: 2026-11-14T18:43:50Z

theme: comments-questions

release:

created: 2026-11-14T18:43:50Z

blocks: []

related: []

parent: TCK-1hys

rank: 3637248
---

# Description

A "Need more context" action on an open question sets a `clarify` flag with an optional note ("clarify why this and that"). Not a new status: the question stays `open`.
- Surfaced to the agent: `question list` (a marker + the note), `brief`, and `next`/`ready` output hints.
- The agent responds by editing the question in place (TCK-sydn: reword/expand context, options) — the edit clears the flag; history keeps the note and the revision.
- SSE event + inbox marker ("waiting on agent") so the human sees it's pending on the other side.
Contract: new event in `discussion.jsonl`, JSON field `clarify: {note, by, date} | null`, goldens.


## Also: changing an answer before resolve (found 2026-11-14)
On TCK-sydn the user approved one suggestion, then wanted another and couldn't un-approve the first — the correction ended up in a free-text answer and both suggestions stayed approved. Until a question is resolved, the human must be able to change their decision in place: switch the approved option (single-choice questions replace, not add), edit or clear the free answer. The agent sees the latest decision.
