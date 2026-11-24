---
id: TCK-218a

title: 'Idempotent create — task new --key'

status: done
closed: 2026-11-24T10:09:37Z
status_changed: 2026-11-24T10:09:37Z

theme: cli

release:

created: 2026-11-14T17:56:54Z

blocks: []

related: [TCK-a22h]

parent:

rank:
---

# Description

`ticket task new --key <k>`: if a ticket created with the same key exists, print its id and exit 0 instead of creating a duplicate. Stops duplicate tickets when an agent retries a timed-out command. Key stored per project; shown in `--json`.

Evidence: kata, Agent Kanban v2 idempotency keys (research/reports/SYNTHESIS.md §7 #3).
