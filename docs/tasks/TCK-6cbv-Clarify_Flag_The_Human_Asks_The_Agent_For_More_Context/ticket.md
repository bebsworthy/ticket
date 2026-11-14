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
