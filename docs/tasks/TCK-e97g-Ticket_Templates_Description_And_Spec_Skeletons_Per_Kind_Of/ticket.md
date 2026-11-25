---
id: TCK-e97g

title: 'Ticket templates — description and spec skeletons per kind of work'

status: done
closed: 2026-11-25T21:49:48Z
status_changed: 2026-11-25T21:49:48Z

theme: cli

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-6se1]

parent:

rank:
---

# Description

## Why

Agents and humans re-type the same structure (Goal / Tests / Scope / Acceptance) or forget parts of it. A template makes the structure a choice, not a memory exercise.

## Source

ppm-lite IDEA-006 Issue Template Kits (`~/wip/ppm-lite/ideas/IDEA-006-issue-template-kits.md`) — templates with defaults, starter markdown/checklist, default relations; "save this issue as template". IDEA-093 adds intake forms from templates (not relevant here).

## Rough implementation in ticket

- Templates as markdown files in the mirror (e.g. `<task_dir>/_templates/<name>.md` with optional frontmatter for status/theme), git-tracked like themes.
- `task new --template bug "title"` fills description/spec from the file; the SPA composer gets a template picker.
- Note the existing finding in TCK-6se1: identical template headings skew similarity — templates could keep headings but the embedder should skip boilerplate.

## Benefits

- **Agent:** consistent tickets without the skill text carrying the structure.
- **Human:** quick filing of recurring kinds of work (bug, R&D spike, UX pass).
