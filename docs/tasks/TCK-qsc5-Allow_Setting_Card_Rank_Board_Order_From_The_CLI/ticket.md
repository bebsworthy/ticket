---
id: TCK-qsc5
was: TCK-0121

title: Allow setting card_rank (board order) from the CLI

status: done
closed: 2026-11-12T20:59:56Z
status_changed: 2026-11-12T20:59:56Z

theme:

release:

created: 2026-11-12T20:20:56Z

blocks: []

related: [TCK-1gpz]

parent:

rank:
---

# Description

`ticket task <ID> update` rejects `card_rank` ("unknown field"), so an agent cannot record a planned implementation order on the board. Observed 2026-11-12 in BRL while ordering 27 child tickets of BRL-0171; the order had to live in the parent spec. Expose a CLI path (e.g. `task <ID> rank --before/--after <ID>`, or accept card_rank in update).
