---
id: TCK-8ttx
was: TCK-0095

title: 'Palette search rows print raw «» highlight markers'

status: done
closed: 2026-10-22T20:28:17Z
status_changed: 2026-10-22T20:28:17Z

theme: web-ui

release:

created: 2026-10-22T19:21:58Z

blocks: []

related: [TCK-jvaf]

parent:

rank:
---

# Description

Palette result rows render the FTS snippet highlight markers literally: e.g. `KITE-0009 Exponential backoff for «sync» retries`. The `«…»` delimiters (from `crates/ticket/src/store/fts.rs` / render) are printed as text by `snippet()` in `spa/src/components/CommandPalette.svelte`.

## Expected

The SPA splits on the markers and renders the hit as `<mark>` (styled with the accent), never showing the raw delimiters. Check any other surface consuming search snippets (similar panel FTS rows) for the same leak.
