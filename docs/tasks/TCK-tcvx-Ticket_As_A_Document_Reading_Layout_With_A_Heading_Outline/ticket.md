---
id: TCK-tcvx

title: 'Ticket as a document — reading layout with a heading outline'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: web-ui

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-k59a]

parent:

rank: 6406144
---

# Description

## Why

ticket's descriptions and specs are long markdown documents; the detail page is laid out like a form with a sidebar. A reading-first layout makes reviewing an agent's spec easier.

## Source

ppm-lite design handoff `~/wip/ppm-lite/designs/ppm-lite-relooking/project/flair-issue-doc.jsx` (chosen over four alternatives): centred ~720px prose column, large title, properties as icon chips in a floating left margin, a right rail with an outline built from the document's headings plus word count / reading time.

## Rough implementation in ticket

- A reading mode of the detail page (toggle or default for long documents): one column for the active document, metadata collapsed into a compact strip, an outline rail from `##`/`###` headings with scroll-spy and click-to-jump.
- Anchored comment markers stay in the margin; the outline can show comment counts per section.
- Pure SPA work, no API change.

## Benefits

- **Human:** faster review of long specs; jump straight to "Tests" or "Scope".
- **Agent:** indirectly — specs that read well get reviewed (and answered) faster.
