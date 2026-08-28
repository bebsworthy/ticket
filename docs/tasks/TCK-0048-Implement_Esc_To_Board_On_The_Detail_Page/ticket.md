---
id: TCK-0048
title: Implement esc-to-board on the detail page
status: done
theme: web-ui
release:
priority: urgent
created: 2026-08-28T09:14:20Z
modified: 2026-08-28T11:45:52Z
closed: 2026-08-28T11:45:52Z
revision: 49da5b94783094b5
blocks: []
related: [TCK-0069]
---

# Description

The `?` shortcut sheet advertises "esc (detail) — back to the board", but Detail.svelte's only window-level handler is cmd+S (spa/src/routes/Detail.svelte:251); Escape merely blurs the editor textarea. Keyboard users must reach for the pointer or browser back.

**Fix**: window-level Escape handler on Detail routing back to /<code>, respecting dirty-editor guards and open popovers.

Source: research/reports/CURRENT-UI-AUDIT.md F1.
