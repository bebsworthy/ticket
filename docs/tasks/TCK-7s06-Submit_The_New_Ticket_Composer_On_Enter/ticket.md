---
id: TCK-7s06
was: TCK-0049

title: Submit the new-ticket composer on Enter

status: done
closed: 2026-08-28T10:50:33Z
status_changed: 2026-08-28T10:50:33Z

theme: web-ui

release:

created: 2026-08-28T09:14:20Z

blocks: []

related: []

parent:

rank:
---

# Description

The composer placeholder promises "Enter to create", but submission rides only on implicit form submission via the type=submit button (spa/src/components/NewTicketComposer.svelte:80). Automated Enter paths with the field focused and filled did nothing (audit F2) — the first-run flow should not depend on implicit-submission semantics.

**Fix**: explicit onkeydown on the title input: Enter → submit(); Escape keeps cancelling.
