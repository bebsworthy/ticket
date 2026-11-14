---
id: TCK-0131
title: Mirror comments and questions as an append-only event log
status: done
theme: comments-questions
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-14T00:56:50Z
closed: 2026-11-14T00:56:50Z
status_changed: 2026-11-14T00:56:50Z
history:
- backlog@2026-11-13T07:28:26Z
- doing@2026-11-13T23:33:18Z
- done@2026-11-14T00:56:50Z
revision: ebcc97db7abc84fe
blocks: [TCK-0134, TCK-0137]
related: []
parent: TCK-0127
---

# Description

Comments and questions are DB-only, so they never reach other clones. This breaks the agent↔human loop across machines.

- Per ticket `discussion.jsonl`, one event per line: comment added/closed; question asked/answered/approved/resolved/reopened. Import replays the events; `questions.md` stays a generated view.
- Marked `merge=union` in `.gitattributes`.
- Comment and question IDs (`c-000123`, `q-000045`) come from per-clone counters too: switch them to collision-free random IDs, with aliases like the ticket-ID migration.
- Re-anchoring keeps working off the document hashes.
