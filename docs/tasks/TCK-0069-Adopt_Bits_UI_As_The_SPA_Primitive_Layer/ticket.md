---
id: TCK-0069
title: Adopt Bits UI as the SPA primitive layer
status: done
theme: web-ui
release:
created: 2026-08-28T09:47:28Z
modified: 2026-08-28T22:06:34Z
closed: 2026-08-28T22:06:34Z
status_changed: 2026-08-28T22:06:34Z
history:
- backlog@2026-08-28T09:47:28Z
- todo@2026-08-28T16:59:56Z
- done@2026-08-28T22:06:34Z
revision: cda5d364a2cbdc1e
blocks: []
related: [TCK-0045, TCK-0048]
parent:
---

# Description

Research verdict (research/reports/svelte-ui-fit.md, measured; landscape: svelte-ui-frameworks.md): adopt **Bits UI** (headless, Svelte 5 runes) incrementally as the interaction-primitive layer; keep tokens.css canonical; **no Tailwind**. shadcn-svelte/Skeleton rejected — they are Bits/Ark + Tailwind, and their value-add (a pre-designed system) duplicates tokens.css while forcing a styling-system migration over ~2.47k lines of scoped CSS. Ark measured heavier (+12.8 KB gz) with a bigger dep tree.

**Measured** (real Vite 7 builds, /tmp sandbox): primitives set (dialog, dropdown, popover, tooltip, select, combobox, command) = +72.8 KB gz JS, 0 CSS; projected full-adoption end state ≈ 161 KB gz JS (54% of the 300 KB gate). Current app: 89.3 KB gz.

**Adoption path**:
1. Add `bits-ui`; Themes edit/delete modals + ShortcutHelp → `Dialog`/`AlertDialog` (no focus trap/restore today — weakest surfaces); fix the detail-Esc→board gap (TCK-0048) in the same diff.
2. CardMenu → `DropdownMenu` (replaces hand-rolled anchoring from TCK-0045).
3. Comment composer/thread panels → `Popover` (keep clamp semantics via collision config).
4. Migrate only-when-touched: native selects, title tooltips, `confirm()` guards → AlertDialog, RelationsPanel `<ul>` → Combobox. Toasts: keep the hand-rolled aria-live stack (svelte-sonner +9.4 KB is the fallback, not the default).

**Never migrate**: board pointer-DnD + ghost, j/k triage layer, CommandPalette, CommentableDoc + anchored comments.

**Constraints**: keep every `data-testid` and the `{#if open}` render shape per swap so vitest (~203 units) + Playwright stay green; bundle budget re-checked per step (`npm run check:bundle`); dist rebuilt via `just spa` (committed, byte-deterministic).
