---
id: TCK-gfz4
was: TCK-0024

title: Kanban board

status: done
closed: 2026-08-25T23:03:58Z
status_changed: 2026-08-25T23:03:58Z

theme: web-ui

release: 3

created: 2026-08-24T18:00:00Z

blocks: []

related: []

parent:

rank:
---

# Description

The default view (SPEC §7, Q-026): six status columns grouped Open/Closed,
drag-and-drop between columns, cards showing ID + title + theme chip + open-
question badge + blocked indicator. Optimistic status updates with rollback;
keyboard-accessible moves; live updates via SSE.

## Scope

- Column model: idea · backlog · todo · doing | done · canceled (Closed group
  visually separated/collapsed by default).
- DnD (pointer-based, accessible fallback via card menu "Move to…").
- Optimistic PATCH + rollback on error; SSE reordering for external changes.
- Filters: theme, release, text (client-side over fetched list; server `q` when
  FTS is the better tool).

## Acceptance

- Dragging a card updates status via API (with full CLI-equivalent side
  effects: closed_at handling per SPEC §4.1) and survives refresh.
- Blocked indicator when ticket has `blocked_by`; open-question badge count.
- Closed group collapsed by default with counts; expandable.
- Keyboard: focus card → arrow/menu move works; DnD is not the only path
  (agents' a11y bar is low but ours isn't).
- Two boards open in two tabs + one CLI `move` → both update within ~1 s.
