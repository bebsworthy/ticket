---
id: TCK-hwx5
was: TCK-0044

title: CLI allow updating multiple value in one command

status: canceled
closed: 2026-11-24T04:23:53Z
status_changed: 2026-11-24T04:23:53Z

theme: cli

release:

created: 2026-08-27T19:07:36Z

blocks: []

related: [TCK-adk5]

parent:

rank:
---

# Description

Currently the CLI has move and priority but updating both requires calling the CLI twice

A better cli would allow updating all fields at once

Maybe `ticket xxx-0001 set status=xxx priority=zzzz` or which shortcut `ticket xxx-00001 set s=XXXX p=YYYYY`

## Closed in the backlog review, 2026-11-24
Already there: `ticket task <ID> update` takes several fields in one call, and the priority field is gone.
