---
id: TCK-z7vr

title: 'Report: the document, mirror, CLI, API and search'

status: done
closed: 2026-11-24T15:30:43Z
status_changed: 2026-11-24T15:30:43Z

theme: agent-integration

release:

created: 2026-11-24T08:26:41Z

blocks: [TCK-071v, TCK-3ejs, TCK-5mw7]

related: []

parent: TCK-1re7

rank:
---

# Description

First slice of TCK-1re7: a ticket can hold a report, and it travels through git.

**Done when:** `ticket task <ID> report get|set|append|template` works, search finds the text, a second clone imports a pulled report without a conflict, a fresh clone rebuilds it, and no ticket without a report changes a byte.

Traps: the first pull of a report, and clearing one (both in the spec).
