---
id: TCK-hg07

title: Mermaid and images in every markdown surface

status: backlog
closed:
status_changed: 2026-11-14T18:43:50Z

theme: web-ui

release:

created: 2026-11-14T18:43:50Z

blocks: []

related: [TCK-2fpe, TCK-5kha, TCK-se8x]

parent: TCK-1hys

rank: 2424832
---

# Description

Render ```mermaid fences and images in descriptions, specs, comments and questions.
- Mermaid loads lazily (only when a mermaid block is present) to keep the initial-JS budget ≤ 300 KB gzip.
- The renderer is by-construction (no innerHTML): render mermaid with `securityLevel: 'strict'` and show the SVG as an `<img>` (data URL), never injected markup. A render error shows the source as a code block.
- Images: ticket assets and http(s) URLs; sized to the column, click to open full size.
