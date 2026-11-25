---
id: TCK-pksg

title: 'Flaky e2e: asset-embeds comment composer picker and paste'

status: done
closed: 2026-11-25T10:11:54Z
status_changed: 2026-11-25T10:11:54Z

theme: web-ui

release:

created: 2026-11-24T23:28:40Z

blocks: []

related: []

parent:

rank:
---

# Description

`spa/e2e/asset-embeds.spec.ts:277` ("a comment: composer and edit take the picker and a paste") fails now and then: 3 of 20 on `1588faf`, 2 of 10 on the TCK-veh6 tree, under load. It looks like a race on the textarea's selection on the ticket page; not verified.

## Done when
The cause is known (the test or the app), the right side is fixed, and 100 repeats under load pass.
