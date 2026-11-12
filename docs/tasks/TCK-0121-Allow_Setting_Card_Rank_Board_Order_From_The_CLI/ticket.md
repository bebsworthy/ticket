---
id: TCK-0121
title: Allow setting card_rank (board order) from the CLI
status: done
theme:
release:
created: 2026-11-12T20:20:56Z
modified: 2026-11-12T20:59:56Z
closed: 2026-11-12T20:59:56Z
status_changed: 2026-11-12T20:59:56Z
history:
- backlog@2026-11-12T20:20:56Z
- done@2026-11-12T20:59:56Z
revision: 5c58d05baf65a389
blocks: []
related: [TCK-0122]
parent:
---

# Description

`ticket task <ID> update` rejects `card_rank` ("unknown field"), so an agent cannot record a planned implementation order on the board. Observed 2026-11-12 in BRL while ordering 27 child tickets of BRL-0171; the order had to live in the parent spec. Expose a CLI path (e.g. `task <ID> rank --before/--after <ID>`, or accept card_rank in update).
