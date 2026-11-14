---
id: TCK-hp54
was: TCK-0008

title: Theme registry

status: done
closed: 2026-08-24T22:12:32Z
status_changed: 2026-08-24T22:12:32Z

theme: cli

release: 1

created: 2026-08-24T18:00:00Z

blocks: []

related: []

parent:

rank:
---

# Description

Per-project theme registry (SPEC §4.5): `{slug, name, description?, color?}` with
immutable slugs (rename changes display fields only — that's what makes tickets'
slug references rename-safe), a delete guard while referenced, and the
`ticket theme list|add|rename|delete` commands.

## Scope

- `theme add <name> [--slug] [--description] [--color]` (slug derived when omitted).
- `theme rename <slug> --name/--description/--color` (never changes slug).
- `theme delete <slug>` — refused while tickets reference it (message lists them).
- `theme list` → markdown table.

## Acceptance

- Slug charset `[a-z0-9-]`, derived from name, collisions rejected with suggestions.
- Rename of a referenced theme is instant and reference-safe (no ticket writes).
- Delete guard reports referencing ticket IDs; delete of unreferenced theme works
  and is recoverable only via re-add (documented).
- `task new --theme X` / `update {"theme": X}` validate against the registry.
