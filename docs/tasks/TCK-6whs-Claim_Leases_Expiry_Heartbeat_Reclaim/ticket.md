---
id: TCK-6whs

title: 'Claim leases — expiry, heartbeat, reclaim'

status: done
closed: 2026-11-24T11:15:31Z
status_changed: 2026-11-24T11:15:31Z

theme: cli

release:

created: 2026-11-14T17:56:54Z

blocks: []

related: [TCK-1znc, TCK-sc5p]

parent:

rank:
---

# Description

An agent that dies or compacts after `claim` holds the ticket forever. Add `claim --ttl <dur>` (configurable default), `ticket task <ID> heartbeat`, `reclaim` (takes an expired lease) and expiry on the card face. A lost race keeps a distinct exit code from other errors (beads exit 13 pattern). `next`/`ready` treat an expired lease as unassigned.

Evidence: beads v1.3 leases + #5681 (configurable expiry), Backlog.md #937/#1063, Cline lost-write #674 (research/reports/SYNTHESIS.md §4 theme 3, §7 #2). Feeds agent presence (TCK-1znc).

## Merged from TCK-1znc (backlog review 2026-11-24)
Already shipped: agent identity (`TICKET_AGENT`, TCK-rcvp) and the assignee badge on the card, so `task start --agent` is not needed. Left, and in scope here: the card shows since when a ticket is held ("agent name · since 14:02"), and a stale claim ages visibly. Plain string attribution, no crypto. Filtering an activity view by agent belongs to TCK-9trw.
