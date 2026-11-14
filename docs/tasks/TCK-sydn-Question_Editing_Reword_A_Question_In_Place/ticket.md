---
id: TCK-sydn
was: TCK-0091

title: 'Question editing — reword a question in place'

status: backlog
closed:
status_changed: 2026-11-14T19:18:05Z

theme:

release:

created: 2026-09-14T17:42:10Z

blocks: [TCK-6cbv]

related: [TCK-tra2]

parent: TCK-1hys

rank: 3940352
---

# Description

Questions are append-only today (`add`/`answer`/`approve`/`resolve` — no edit, no remove). When a question goes out poorly worded, the only fix is `resolve` + re-`add`, which pollutes the question log with a dead entry and splits the discussion across two qids.

Allow editing a question's wording in place so it can be clarified for understanding without polluting the history. Contrast with comments, which already have `edit`/`remove`.


## Decision 2026-11-14 (Questions v2, TCK-1hys)
Question editing is primarily the agent's response to a **clarify flag** (TCK-6cbv): the human asks for more context with an optional note, the agent edits the question in place, the edit clears the flag. Re-check this ticket's spec and open questions against that before implementing.
