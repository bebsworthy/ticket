---
id: TCK-tawn

title: 'Readable per-ticket activity — status, comments, questions, links in one feed'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: web-ui

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-9trw, TCK-sscm]

parent:

rank: 6324224
---

# Description

## Why

A ticket's story is spread across tabs: status history (sidebar/history page), comments, questions, links, assets. There's no single "what happened to this ticket" view.

## Source

ppm-lite IDEA-012 Human-Readable History Timeline (change cards like "status todo → doing" instead of raw JSON) and IDEA-058 Unified Issue Activity Feed (comments + history in one stream with filter chips) — `~/wip/ppm-lite/ideas/`; the issue-editor audit flagged raw-JSON history as severity 4 (`~/wip/ppm-lite/docs/audits/ux/issue-editor/`).

## Rough implementation in ticket

- An Activity tab on the detail page merging, by time: status history entries (with actor), comments, question events (asked / answered / reopened), link adds/removes and asset adds when recorded, rendered as one-line sentences.
- Filter chips by kind. CLI: `ticket task <ID> activity`.
- Builds on the event persistence in TCK-9trw; until then, only what's already stored with timestamps.

## Benefits

- **Human:** understand a ticket's history at a glance.
- **Agent:** a compact chronological context when resuming someone else's ticket.
