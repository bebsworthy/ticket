---
id: TCK-s19b

title: 'Reason note on a status change: --reason on move, update and claim'

status: done
closed: 2026-11-24T10:43:29Z
status_changed: 2026-11-24T10:43:29Z

theme: core

release:

created: 2026-11-14T17:56:54Z

blocks: []

related: [TCK-1re7, TCK-5mw7, TCK-6n4p, TCK-9kq8]

parent:

rank:
---

# Description

An optional `--reason "…"` on `move` / `update` / `claim`: a note on one status change, carrying the reason for going past an advisory warning. A warning fired without a reason suggests re-running with `--reason`; it never blocks. In the web UI the warning toast offers "Add reason". Not a comment: comments must anchor to a span of the description or spec.

**Stored** as a new event in `discussion.jsonl` (q-hqrp0q1), so `LOG_VERSION` goes to 3. TCK-1re7 needs the same bump for comments on a report: land them together, or take one bump each.

## Scope change (2026-11-24, TCK-1re7 q-7b8nkdw)
Closing evidence (message, test command, commit) moved to the report of TCK-1re7. This ticket keeps only the reason note. It was "Close with evidence — done carries a message, test command or commit":

> `ticket task <ID> move done --evidence "<msg>" [--test <cmd>] [--commit <sha>]` records a completion claim in history; the detail page and `brief` show it. Turns "agent says done" into a checkable claim without the full checklist gate (TCK-6n4p builds on this).
>
> Evidence: kata close-as-claim + audit_closes, Pad (research/reports/SYNTHESIS.md §5, §7 #4).

Merged from TCK-9kq8 (backlog review 2026-11-24).
