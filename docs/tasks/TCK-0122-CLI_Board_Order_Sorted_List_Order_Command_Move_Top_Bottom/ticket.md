---
id: TCK-0122
title: 'CLI board order: sorted list, order command, move --top/--bottom, next'
status: done
theme:
release:
created: 2026-11-12T20:27:07Z
modified: 2026-11-12T20:59:56Z
closed: 2026-11-12T20:59:56Z
status_changed: 2026-11-12T20:59:56Z
history:
- doing@2026-11-12T20:27:07Z
- done@2026-11-12T20:59:56Z
revision: b6e4d66c582e09b5
blocks: []
related: [TCK-0121]
parent:
---

# Description

Agents using only the CLI conclude the tracker has no ordering: `ticket list` sorts by ticket number and never shows the board's per-column order (`card_rank`, TCK-0080). Expose the board order on the CLI so the queue an agent reads is the queue a human arranged. Supersedes q-000020 ("board-only ordering in v1") by the user's decision of 2026-11-12.

## Scope

- `ticket list` sorts by board order by default: open lanes doing → todo → backlog → idea, each by rank; then done, canceled most-recently-closed first. `--sort num` keeps creation order. A `#` column (and `board_position` on JSON rows) shows the 1-based position in the ticket's column.
- `ticket order <status> [get|set]`: read a column's order, or set it declaratively from stdin (IDs in order; listed first, unlisted keep their relative order after). One transaction; same semantics as a `_board.md` hand edit.
- `ticket task <ID> move <status> --top|--bottom`.
- `ticket next [--status S] [--brief]`: the first unblocked ticket of the todo column (or S).
- SPEC §6, goldens + MD_FMT_VERSION, skill text, CHANGELOG.

The API's list order is unchanged (`num`); the SPA orders client-side.
