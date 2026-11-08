---
id: TCK-0095
title: 'Palette search rows print raw «» highlight markers'
status: done
theme: web-ui
release:
created: 2026-10-22T19:21:58Z
modified: 2026-10-22T20:28:17Z
closed: 2026-10-22T20:28:17Z
status_changed: 2026-10-22T20:28:17Z
history:
- todo@2026-10-22T19:21:58Z
- done@2026-10-22T20:28:17Z
revision: 7a8d6138aabf92c9
blocks: []
related: [TCK-0094]
parent:
---

# Description

Palette result rows render the FTS snippet highlight markers literally: e.g. `KITE-0009 Exponential backoff for «sync» retries`. The `«…»` delimiters (from `crates/ticket/src/store/fts.rs` / render) are printed as text by `snippet()` in `spa/src/components/CommandPalette.svelte`.

## Expected

The SPA splits on the markers and renders the hit as `<mark>` (styled with the accent), never showing the raw delimiters. Check any other surface consuming search snippets (similar panel FTS rows) for the same leak.
