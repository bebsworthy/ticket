---
id: TCK-qy1r

title: 'Flaky e2e: project menu loses an arrow key; asset viewer counts too few bytes'

status: done
closed: 2026-11-24T11:43:33Z
status_changed: 2026-11-24T11:43:33Z

theme: web-ui

release:

created: 2026-11-24T09:53:57Z

blocks: []

related: []

parent:

rank:
---

# Description

## Problem
`spa/e2e/sidebar.spec.ts:76` ("the project menu by keyboard") fails about one run in three under load (`npx playwright test e2e/sidebar.spec.ts:76 --repeat-each=25`: 8 of 25 failed on 2026-11-24; now and then in a full `just e2e`). After Enter opens the project menu and the first project has the focus, ArrowDown does not move the focus to the second one. It stays "inactive" for the whole 5 s, so it is not only a slow assertion.

Found while verifying TCK-8aa8. The menu comes from TCK-f5at (`ProjectSwitcher.svelte`).

## Suspect (not verified)
The menu refreshes its project counts when it opens. If that re-renders the rows between the focus and the key press, a fast keyboard user would lose the first key too. Find out whether it is the menu or only the test.

## Done when
The cause is known and fixed (the menu if it drops the key, the test if not), and the test passes 100 repeats.

## Second flaky test (added 2026-11-24)
`spa/e2e/asset-viewer.spec.ts:256` ("a 5 MiB text transfers about 1 MiB") sometimes counts 986598 bytes where it expects at least 1048576. The same number came up in two separate runs, so one last chunk is probably not counted yet when the test reads the total (not verified). It passes 15 of 15 alone. Its two later tests then do not run.
Done when this one is fixed too, without loosening what it checks.
