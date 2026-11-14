---
id: TCK-n6vb
was: TCK-0051

title: Serialize board filters into the URL

status: done
closed: 2026-08-28T13:26:44Z
status_changed: 2026-08-28T13:26:44Z

theme: web-ui

release:

created: 2026-08-28T09:14:20Z

blocks: []

related: []

parent:

rank:
---

# Description

Board theme/release/find/sort live in component state; router.svelte.ts carries only the path — filtered views cannot be bookmarked, shared, or survive a reload (audit F4). Also the substrate for future saved views.

**Fix**: query params on /<code> (?theme=…&release=…&q=…&sort=…), restored on mount, replace-state on change, and reflected by the `clear` action.
