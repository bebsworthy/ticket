---
id: TCK-0060
title: Similar-tickets panel on the detail page
status: done
theme: search
release:
created: 2026-08-28T09:14:37Z
modified: 2026-08-28T19:20:23Z
closed: 2026-08-28T19:20:23Z
status_changed: 2026-08-28T19:20:23Z
history:
- backlog@2026-08-28T09:14:37Z
- done@2026-08-28T19:20:23Z
revision: 3cd15c8a501943ce
blocks: []
related: []
parent:
---

# Description

/api/tasks/{id}/similar exists (embeddings build) but has no UI (audit J9) — dedupe + discovery is the one capability no competitor in the landscape has.

**Add**: a "similar tickets" panel on detail (ranked links, click to open); graceful 501/empty fallback when built without --features embeddings.
