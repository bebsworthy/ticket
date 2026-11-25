---
id: TCK-rzaz

title: 'CLI: a unique partial ticket id is accepted by read commands'

status: done
closed: 2026-11-25T12:08:45Z
status_changed: 2026-11-25T12:08:45Z

theme: core

release:

created: 2026-11-25T00:19:01Z

blocks: []

related: [TCK-f8z6]

parent:

rank:
---

# Description

Decided on TCK-f8z6 (q-hs27jn6, option 2; ADR 0005 §3.5 and §4 item 3). The frozen help and goldens may move.

Read commands accept a unique partial id. Rules from the ADR:

- **Reads only.** `resolve_ticket_id` runs first in every core, writes included, so writes must keep refusing a partial id.
- Exact match first; several matches are listed and refused.
- At least 3 characters, with a letter (digits stay the legacy ids).
- Never saved anywhere.
