---
id: TCK-39jc

title: Release notes from a release number

status: canceled
closed: 2026-11-24T04:23:53Z
status_changed: 2026-11-24T04:23:53Z

theme: cli

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: []

parent:

rank:
---

# Description

## Why

Tickets already carry a `release` target. When a release ships, the notes are the done tickets in it, grouped by theme — currently written by hand (and CHANGELOG lines are written per ticket).

## Source

ppm-lite IDEA-088 Selection-Based Release Notes Builder (`~/wip/ppm-lite/ideas/IDEA-088-selection-based-release-notes-builder.md`) — groups into New / Improved / Fixed, links and summaries, editable markdown output.

## Rough implementation in ticket

- `ticket release notes <N>`: done tickets with `release = N`, grouped by theme (theme name as heading), one line per ticket (`title — ID`), canceled listed separately or omitted, still-open tickets in the release flagged at the bottom.
- `--json` for agents to rewrite; the first paragraph of the description could serve as an optional summary.

## Benefits

- **Human:** release notes and a "what's still open in this release" check for free.
- **Agent:** a reliable source for writing CHANGELOG entries.

## Closed in the backlog review, 2026-11-24
The release field is unused: no ticket created after 2026-08-24 has one.
