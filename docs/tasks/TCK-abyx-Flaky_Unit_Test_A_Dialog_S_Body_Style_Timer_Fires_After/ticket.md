---
id: TCK-abyx

title: 'Flaky unit test: a dialog''s body-style timer fires after leave.test.ts is gone'

status: done
closed: 2026-11-25T17:53:41Z
status_changed: 2026-11-25T17:53:41Z

theme: web-ui

release:

created: 2026-11-25T11:13:50Z

blocks: []

related: []

parent:

rank:
---

# Description

`just check` failed once (2026-11-25, load 33) with all 1,432 tests passed: `ReferenceError: document is not defined` in bits-ui `body-scroll-lock.svelte.js`, "originated in tests/leave.test.ts".

bits-ui resets the body's style 24 ms after a dialog closes. A file whose last test unmounts an open dialog can end before that, and the timer fires without a DOM. `assetViewer.test.ts` mounts a dialog too.

## Done when
No such timer outlives its test file (in `helpers.ts`, once for all), shown by a run that fails without the change.
