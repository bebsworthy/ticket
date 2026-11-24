---
id: TCK-jg75

title: Ticket views get URLs and one shared filter row

status: done
closed: 2026-11-24T04:06:45Z
status_changed: 2026-11-24T04:06:45Z

theme: web-ui

release:

created: 2026-11-24T03:33:56Z

blocks: [TCK-f5at, TCK-rxzg]

related: []

parent: TCK-a1hx

rank:

assignee: agent:claude for Boyd
---

# Description

Part 1 of TCK-a1hx. Board, List, Timeline and Plan each get a URL and share one filter row, under today's top bar.

- Tabs become Board, List, Timeline, Plan, Questions, Themes. The Board/List toggle goes away. History is renamed Timeline.
- Text, theme, release and parent filters are kept when switching views. Plan shows the row in TCK-rxzg; here it only carries the filters.
- Timeline's less-used options move into a Display menu (q-5p331y0).
- `/:code` opens the last view used; `/:code/history` redirects to `/:code/timeline`.
- A ticket page highlights the view it came from; Esc and the breadcrumb go back there with its filters.
