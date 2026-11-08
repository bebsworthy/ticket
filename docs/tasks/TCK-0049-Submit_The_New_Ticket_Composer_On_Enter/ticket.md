---
id: TCK-0049
title: Submit the new-ticket composer on Enter
status: done
theme: web-ui
release:
created: 2026-08-28T09:14:20Z
modified: 2026-08-28T10:50:33Z
closed: 2026-08-28T10:50:33Z
status_changed: 2026-08-28T10:50:33Z
history:
- todo@2026-08-28T09:14:20Z
- done@2026-08-28T10:50:33Z
revision: 199742fb75549b88
blocks: []
related: []
parent:
---

# Description

The composer placeholder promises "Enter to create", but submission rides only on implicit form submission via the type=submit button (spa/src/components/NewTicketComposer.svelte:80). Automated Enter paths with the field focused and filled did nothing (audit F2) — the first-run flow should not depend on implicit-submission semantics.

**Fix**: explicit onkeydown on the title input: Enter → submit(); Escape keeps cancelling.
