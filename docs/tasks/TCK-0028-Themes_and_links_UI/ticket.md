---
id: TCK-0028
title: Themes and links UI
status: done
theme: web-ui
release: 3
created: 2026-08-24T18:00:00Z
modified: 2026-08-26T17:44:20Z
closed: 2026-08-26T17:44:20Z
status_changed: 2026-08-26T17:44:20Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-26T17:44:20Z
revision: 0cc0cf652c7ab901
blocks: []
related: []
parent:
---

# Description

Management surfaces for the two registries (SPEC §7): a theme manager
(list/create/edit display fields + color, delete with the reference guard
surfaced usefully) and the link-management polish — search picker quality,
inline cycle-warning display, and a transitive blocked-chain line in the ticket
sidebar. Presentation only; all semantics live in the store layer
(TCK-0007/0008).

## Scope

- `/:code/themes`: table with usage counts, create form with live slug
  preview, edit modal (slug immutable, shown with rationale), delete with
  referencing-ticket list on 409.
- Link picker component (shared with TCK-0025): debounced search, keyboard
  nav, duplicate/self exclusion, suggestions.
- Cycle warning rendered inline (exact CLI text) after a cycle-closing add.
- `GET /api/tasks/:id/chain` → blocked-chain line (`A ← B ← C`).

## Acceptance

- Theme rename updates display everywhere immediately (SSE) without touching
  ticket references (rename-safe slugs observable in-product).
- Delete of referenced theme refused with a linked ticket list; unreferenced
  deletes cleanly.
- Slug preview matches the server's derivation (parity-checked in tests).
- Chain line correct on a 4-deep fixture, absent when unblocked.
