---
id: TCK-s19b

title: 'Close with evidence — done carries a message, test command or commit'

status: backlog
closed:
status_changed: 2026-11-14T17:56:54Z

theme: core

release:

created: 2026-11-14T17:56:54Z

blocks: []

related: [TCK-6n4p, TCK-9kq8]

parent:

rank: 5111808
---

# Description

`ticket task <ID> move done --evidence "<msg>" [--test <cmd>] [--commit <sha>]` records a completion claim in history; the detail page and `brief` show it. Turns "agent says done" into a checkable claim without the full checklist gate (TCK-6n4p builds on this).

Evidence: kata close-as-claim + audit_closes, Pad (research/reports/SYNTHESIS.md §5, §7 #4).
