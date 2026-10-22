---
id: TCK-0094
title: 'Command palette can''t jump by ticket id despite advertising it'
status: done
theme: web-ui
release:
created: 2026-10-22T19:21:58Z
modified: 2026-10-22T20:32:05Z
closed: 2026-10-22T20:32:05Z
revision: 60637e00da3effa8
blocks: []
related: [TCK-0095]
---

# Description

The command palette advertises "type a fragment of a title (or a ticket ID)" (`spa/src/components/CommandPalette.svelte` header comment; placeholder "Jump to a ticket…"), but ID input never matches: `KITE-0003`, `kite-3`, `0003` and `3` all return no rows. `runSearch` only calls `/api/search` with `scope=title` then `scope=all`, and FTS doesn't index ids.

## Expected

- An exact id (`KITE-0003`, case-insensitive) jumps straight to that ticket as the first row.
- A bare number (`3`, `0003`) and `<code>-<n>` without padding resolve to the current project's ticket.
- Works for closed tickets too (palette is all-status by design).
