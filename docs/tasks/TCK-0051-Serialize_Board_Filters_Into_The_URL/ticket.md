---
id: TCK-0051
title: Serialize board filters into the URL
status: todo
theme: web-ui
release:
priority: urgent
created: 2026-08-28T09:14:20Z
modified: 2026-08-28T09:14:21Z
closed:
revision: 751653a9ec18f46a
blocks: []
related: []
---

# Description

Board theme/release/find/sort live in component state; router.svelte.ts carries only the path — filtered views cannot be bookmarked, shared, or survive a reload (audit F4). Also the substrate for future saved views.

**Fix**: query params on /<code> (?theme=…&release=…&q=…&sort=…), restored on mount, replace-state on change, and reflected by the `clear` action.
