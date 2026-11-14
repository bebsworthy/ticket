---
id: TCK-6whs

title: 'Claim leases — expiry, heartbeat, reclaim'

status: backlog
closed:
status_changed: 2026-11-14T17:56:54Z

theme: cli

release:

created: 2026-11-14T17:56:54Z

blocks: []

related: [TCK-1znc, TCK-sc5p]

parent:

rank: 4980736
---

# Description

An agent that dies or compacts after `claim` holds the ticket forever. Add `claim --ttl <dur>` (configurable default), `ticket task <ID> heartbeat`, `reclaim` (takes an expired lease) and expiry on the card face. A lost race keeps a distinct exit code from other errors (beads exit 13 pattern). `next`/`ready` treat an expired lease as unassigned.

Evidence: beads v1.3 leases + #5681 (configurable expiry), Backlog.md #937/#1063, Cline lost-write #674 (research/reports/SYNTHESIS.md §4 theme 3, §7 #2). Feeds agent presence (TCK-1znc).
