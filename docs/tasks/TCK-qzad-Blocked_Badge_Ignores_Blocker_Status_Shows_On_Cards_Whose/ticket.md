---
id: TCK-qzad
was: TCK-0093

title: 'Blocked badge ignores blocker status — shows on cards whose blockers are all done'

status: done
closed: 2026-10-22T20:22:56Z
status_changed: 2026-10-22T20:22:56Z

theme: web-ui

release:

created: 2026-10-22T19:21:58Z

blocks: []

related: [TCK-g9rz]

parent:

rank:
---

# Description

Board cards show `⛓ blocked` whenever a ticket has ANY blocked-by link, regardless of the blocker's status (`spa/src/components/TicketCard.svelte`: `blocked = blocked_by.length > 0`).

Example: TCK-vrm8 shows "blocked" on the board, but its only blocker TCK-649q is `done`.

## Expected

The badge renders only when at least one blocker is still in an Open status (idea/backlog/todo/doing). Ideally the count of open blockers rides the list row (see the board N+1 ticket) so the card doesn't need a per-card fetch to decide.
