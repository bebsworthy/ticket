---
id: TCK-knz5
was: TCK-0048

title: Implement esc-to-board on the detail page

status: done
closed: 2026-08-28T11:45:52Z
status_changed: 2026-08-28T11:45:52Z

theme: web-ui

release:

created: 2026-08-28T09:14:20Z

blocks: []

related: [TCK-3fbb]

parent:

rank:
---

# Description

The `?` shortcut sheet advertises "esc (detail) — back to the board", but Detail.svelte's only window-level handler is cmd+S (spa/src/routes/Detail.svelte:251); Escape merely blurs the editor textarea. Keyboard users must reach for the pointer or browser back.

**Fix**: window-level Escape handler on Detail routing back to /<code>, respecting dirty-editor guards and open popovers.

Source: research/reports/CURRENT-UI-AUDIT.md F1.
