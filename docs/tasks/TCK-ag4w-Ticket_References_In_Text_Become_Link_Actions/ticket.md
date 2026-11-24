---
id: TCK-ag4w

title: Ticket references in text become link actions

status: done
closed: 2026-11-24T12:37:42Z
status_changed: 2026-11-24T12:37:42Z

theme: web-ui

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-9hkw, TCK-kzns]

parent:

rank:
---

# Description

## Why

Descriptions and comments mention other tickets (`TCK-k3v9`) constantly, but the mention is only text: no hover title/status, and making it a real link means a separate trip to the relations picker.

## Source

ppm-lite IDEA-071 Comment Reference Link Actions (`~/wip/ppm-lite/ideas/IDEA-071-comment-reference-link-actions.md`) — `#ABC-123` renders as a chip with Open / Relates / Blocks / Blocked-by; one click creates the link; shows "linked" when it exists. Also the `#` reference autocomplete of ppm-lite's Tiptap editor (`apps/web/src/features/markdown-editor/`).

## Rough implementation in ticket

- The markdown renderer recognises this project's ids (canonical and legacy aliases) and renders a chip: status dot + title tooltip, click opens the peek.
- A small menu on the chip: add as related / blocks / blocked by / parent — POSTing the existing links route; already-linked shows its kind.
- Optional: a "mentioned in" list on the target (backlinks), computed from FTS on the id token.

## Benefits

- **Human:** navigation and linking from where tickets are discussed.
- **Agent:** mentions written in prose can be promoted to real links the CLI and `ready` respect.
