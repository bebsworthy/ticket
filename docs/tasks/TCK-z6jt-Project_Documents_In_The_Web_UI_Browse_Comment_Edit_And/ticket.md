---
id: TCK-z6jt

title: 'Project documents in the web UI: browse, comment, edit and create markdown'

status: done
closed: 2026-11-25T03:58:31Z
status_changed: 2026-11-25T03:58:31Z

theme: web-ui

release:

created: 2026-11-24T21:40:01Z

blocks: []

related: []

parent:

rank:
---

# Description

## Why

The web UI is where the human reviews, but it only shows tickets. A project's other documents (architecture, ADRs, research, READMEs) are read elsewhere, and there is no way to comment on them so that an agent gets the comment.

## Scope (asked by Boyd, 2026-11-24)

1. Browse the project's markdown, rendered, with relative links that resolve. `ticket serve` only.
2. Edit those files.
3. Create new files.
4. Comment on them, so that the agent gets the comment (this one adds CLI).

The task dir is left out: its content is already shown as tickets.

## Order

Browse, then comments, then edit and create (the order I recommended; the open decisions are questions on the children).

## Constraints shared by the children

- **Files on disk are authoritative**, unlike tickets: SQLite holds no copy of them. This is a new rule beside invariant 1 of `docs/ARCHITECTURE.md`, to be written in SPEC.
- SPEC §1 needs a line too: today it describes a tracker, not a project's documents.
- `ticket serve` has no auth and can be reached through a tunnel (TCK-vrm8), so every path rule is enforced by the server.
