---
id: TCK-0071
title: 'Silence the two radiogroup a11y warnings — tabindex on the suggest group'
status: done
theme:
release:
priority: none
created: 2026-08-28T13:32:32Z
modified: 2026-08-28T13:35:00Z
closed: 2026-08-28T13:35:00Z
revision: ceed54bad7e22f39
blocks: []
related: []
---

# Description

Every `vite build` (and thus `just spa` / `just check` SPA gates) emits two warnings, untouched since TCK-0042:

- `src/routes/Detail.svelte:858` — a11y_interactive_supports_focus
- `src/routes/Questions.svelte:239` — a11y_interactive_supports_focus

"Elements with the 'radiogroup' interactive role must have a tabindex value."

The groups wrap `<button role="radio">` suggestions and carry an ArrowUp/ArrowDown handler (`suggestionKeys`) that mutates selection state without moving DOM focus — the buttons are the only tab stops.

**Fix**: `tabindex="-1"` on each `role="radiogroup"` div — satisfies the rule, adds no tab stop, no behavior change (bubbled keydowns still reach the group handler).

**Acceptance**: `npx vite build` warns zero; SPA gates + Playwright green.
