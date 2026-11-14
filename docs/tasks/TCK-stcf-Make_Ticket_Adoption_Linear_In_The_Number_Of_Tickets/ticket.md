---
id: TCK-stcf
was: TCK-0142

title: Make ticket adoption linear in the number of tickets

status: done
closed: 2026-11-14T21:29:43Z
status_changed: 2026-11-14T21:29:43Z

theme: mirror-sync

release:

created: 2026-11-14T06:02:36Z

blocks: []

related: [TCK-23gt]

parent:

rank:
---

# Description

Found by ADR 0003 (TCK-23gt): a fresh-database adopt-all is quadratic — 95 s at 10,000 tickets (release) vs 2.1 s for a clean sync. Profiling: `scan_owned_dirs` lists the whole task dir once per ticket (37% of samples) and `mirror_states_with_prefix` filters with `substr`, scanning the table on every call (26%).

- Give `mirror_states_with_prefix` a primary-key range filter; list the task dir once per sync pass.
- Target: 10k adopt-all ≤ 10 s; add a perf_ budget test.
