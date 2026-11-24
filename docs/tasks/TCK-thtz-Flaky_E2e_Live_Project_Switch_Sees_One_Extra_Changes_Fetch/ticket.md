---
id: TCK-thtz

title: 'Flaky e2e: live project switch sees one extra /changes fetch'

status: done
closed: 2026-11-24T22:58:43Z
status_changed: 2026-11-24T22:58:43Z

theme: web-ui

release:

created: 2026-11-24T20:51:54Z

blocks: []

related: []

parent:

rank:
---

# Description

`spa/e2e/resilience.spec.ts:145` ("live project switch: A's stream closes, B's opens, A's events reach nothing in B") fails about 2 to 3% of runs because one `/api/projects/RSB/changes` fetch lands after the test clears its call list. Seen on 2026-11-24, also on commits from before that day's changes.

## Done when
It is known whether the fetch is a late one the test should wait for or one the app should not make; the right side is fixed; the test passes 100 times in a row.


## Also flaky: comments.spec.ts (added 2026-11-24)

Under load (average 14 to 23), `npx playwright test --project=desktop comments.spec --repeat-each=60` fails 1 to 5 of 540. Without TCK-bkn1: 8 of about 1040, all in test (c), line 310. With it: 6 of about 1080, in (c) and (g), line 486; plus (g) twice and (a), line 174, once in other runs. In (g), `getComputedStyle(el).boxShadow` reads `""`: the element was replaced between the lookup and the read. (g) was never seen without TCK-bkn1, in about 170 runs.

Done when the cause is known for each of (a), (c) and (g): the test races a legitimate re-render, or the document renders once too often on load. The right side is fixed, and 100 repeats under load pass.
