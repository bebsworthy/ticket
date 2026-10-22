---
id: TCK-0094
title: 'Command palette can''t jump by ticket id despite advertising it'
status: todo
theme: web-ui
release:
created: 2026-10-22T19:21:58Z
modified: 2026-10-22T19:21:59Z
closed:
revision: 51ae0d248e592535
blocks: []
related: [TCK-0095]
---

# Description

The command palette advertises "type a fragment of a title (or a ticket ID)" (`spa/src/components/CommandPalette.svelte` header comment; placeholder "Jump to a ticket…"), but ID input never matches: `KITE-0003`, `kite-3`, `0003` and `3` all return no rows. `runSearch` only calls `/api/search` with `scope=title` then `scope=all`, and FTS doesn't index ids.

## Expected

- An exact id (`KITE-0003`, case-insensitive) jumps straight to that ticket as the first row.
- A bare number (`3`, `0003`) and `<code>-<n>` without padding resolve to the current project's ticket.
- Works for closed tickets too (palette is all-status by design).
