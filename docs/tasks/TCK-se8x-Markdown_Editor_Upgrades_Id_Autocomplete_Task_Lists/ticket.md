---
id: TCK-se8x

title: 'Markdown editor upgrades — id autocomplete, task lists, callouts, toggles'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: web-ui

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-hg07, TCK-pk5y]

parent:

rank: 6389760
---

# Description

## Why

Descriptions and specs are the heart of a ticket. The editor is a source textarea plus preview; common authoring needs (referencing a ticket, checklists, callouts, collapsible detail) need manual syntax.

## Source

ppm-lite markdown editor `~/wip/ppm-lite/apps/web/src/features/markdown-editor/` (slash menu, `#` ticket reference autocomplete inserted as plain text, `<details>` toggle sections, Mermaid, smart paste of a URL over a selection); extension catalog with adoption tiers `~/wip/ppm-lite/docs/research/technical/markdown-extensions-catalog.md` (tier 1: tables, task lists, strikethrough, autolinks; tier 2: `> [!NOTE]` alerts, footnotes, Mermaid).

## Rough implementation in ticket

- Source editor: `#`/id-prefix autocomplete for ticket ids, paste-URL-over-selection makes a link, a small slash menu for headings / task list / table / code / callout.
- Renderer: GitHub-style alerts, `<details>` (as markdown-safe syntax), task-list checkboxes; Mermaid is TCK-hg07.
- Everything stays plain markdown so the mirror and the CLI are unaffected.

## Benefits

- **Human:** faster editing and nicer reading of specs.
- **Agent:** none directly — output stays plain markdown — but richer conventions (callouts, checklists) render properly for the reviewer.
