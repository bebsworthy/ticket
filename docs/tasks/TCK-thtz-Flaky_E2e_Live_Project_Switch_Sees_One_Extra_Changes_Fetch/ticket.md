---
id: TCK-thtz

title: 'Flaky e2e: live project switch sees one extra /changes fetch'

status: backlog
closed:
status_changed: 2026-11-24T20:51:54Z

theme: web-ui

release:

created: 2026-11-24T20:51:54Z

blocks: []

related: []

parent:

rank: 7077888
---

# Description

`spa/e2e/resilience.spec.ts:145` ("live project switch: A's stream closes, B's opens, A's events reach nothing in B") fails about 2 to 3% of runs because one `/api/projects/RSB/changes` fetch lands after the test clears its call list. Seen on 2026-11-24, also on commits from before that day's changes.

## Done when
It is known whether the fetch is a late one the test should wait for or one the app should not make; the right side is fixed; the test passes 100 times in a row.
