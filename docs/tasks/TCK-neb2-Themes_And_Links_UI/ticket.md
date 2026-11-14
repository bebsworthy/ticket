---
id: TCK-neb2
was: TCK-0028

title: Themes and links UI

status: done
closed: 2026-08-26T17:44:20Z
status_changed: 2026-08-26T17:44:20Z

theme: web-ui

release: 3

created: 2026-08-24T18:00:00Z

blocks: []

related: []

parent:

rank:
---

# Description

Management surfaces for the two registries (SPEC §7): a theme manager
(list/create/edit display fields + color, delete with the reference guard
surfaced usefully) and the link-management polish — search picker quality,
inline cycle-warning display, and a transitive blocked-chain line in the ticket
sidebar. Presentation only; all semantics live in the store layer
(TCK-pbqq/0008).

## Scope

- `/:code/themes`: table with usage counts, create form with live slug
  preview, edit modal (slug immutable, shown with rationale), delete with
  referencing-ticket list on 409.
- Link picker component (shared with TCK-g1d6): debounced search, keyboard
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
