---
id: TCK-c04z

title: 'Detail page: deleted banner, restore, read-only panes for soft-deleted tickets'

status: backlog
closed:
status_changed: 2026-11-15T17:18:44Z

theme: web-ui

release:

created: 2026-11-15T17:18:44Z

blocks: []

related: [TCK-wjqn]

parent:

rank: 5767168
---

# Description

## Problem
A deep link to a soft-deleted ticket (`/<CODE>/t/<ID>`) renders a normal, editable detail page: `Detail.svelte` never reads `deleted`. Users can edit a tombstoned ticket without knowing it's deleted. This was found while speccing TCK-wjqn (q-n4tyf7c); the decision was to give it its own feature ticket.

## Wanted
- A "deleted" banner on the detail page (`data-testid="detail-deleted"`) showing who deleted it and when, plus a Restore action (the same call as `ticket task <ID> restore`) and the CLI restore command.
- Panes are read-only while deleted: no editor, no comment or question composers, no status or relations writes.
- After a restore the page returns to normal live without a reload (SSE).
- The board, palette and search keep excluding deleted tickets, as today.

## Acceptance
- A unit test (Detail mounted with `deleted: true`) shows the banner and no edit affordances.
- An e2e test: soft-delete through the CLI, cold-load the deep link, see the banner, restore, and the page becomes editable.
- Gates: `just check` and `just e2e`.
