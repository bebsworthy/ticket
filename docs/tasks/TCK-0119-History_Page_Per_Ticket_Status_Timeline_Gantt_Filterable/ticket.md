---
id: TCK-0119
title: 'History page — per-ticket status timeline (gantt), filterable'
status: done
theme: core
release:
created: 2026-11-08T06:54:27Z
modified: 2026-11-08T07:51:41Z
closed: 2026-11-08T07:51:41Z
status_changed: 2026-11-08T07:51:41Z
revision: 81a89c7008193a87
blocks: [TCK-0120]
related: [TCK-0057]
parent:
---

# Description

A project **History** page in the SPA: one row per ticket on a shared time axis, each row a sequence of bars colored by status — a gantt of how work actually flowed. Primary interest: the span from first entry into `todo` to `done`.

Built on the status-history table + `GET /api/history` (blocked-by ticket).

## Rendering

- One row per ticket (id · title on the left), x = time. Segments use the board's status colors.
- **Main span = first entry into `todo` → final close.** Pre-todo statuses (`idea`, `backlog`) render faded, behind a `Show earlier statuses` toggle (off by default, remembered per project in localStorage).
- **The final `done` / `canceled` gets no bar** — a small end marker at the close instead. A `done` that was **later reopened** is a real segment (drawn in done color from close to reopen).
- Open tickets extend to *now* with a soft trailing edge.
- Backfilled-approximate segments (synthesized from created/status_changed/closed, not from git) are visually distinguished (hatched or dashed).
- Tooltip per segment: status, start → end (viewer-local, TCK-0107), duration; per row: cycle time (first todo → close) and reopen count.
- Row order: first-todo date (default) or close date; optional grouping by parent (TCK-0116) or theme.
- Zoom: day / week / month; horizontal scroll with a sticky label column; "today" line.
- Click a row → the TCK-0111 peek (`?peek=<ID>`).
- Plain SVG/CSS, no charting dependency; route lazy-loaded so the initial-JS budget (≤ 300 KB gzip) is untouched. Virtualize rows if the filtered set is large.

## Filters (URL-serialized, like the board)

Reuse the board toolbar's find · theme · release · parent, plus status (current), a **date range**, and a range mode: `active in range` (any segment overlaps) vs `closed in range`. Above the chart, one summary line for the filtered set: count, median and p85 cycle time.

## Out of scope

- CLI surface (`ticket task <ID> history`) — frozen-contract change, its own ticket if wanted.
- Activity-feed events (TCK-0057).

Done when: the page renders every rule above against a seeded KITE fixture (reopen, canceled, open, pre-todo, approximate cases); filters round-trip through the URL; Playwright covers the rendering rules + filters; bundle budget gate green; `just check` green; SPEC §7 + CHANGELOG in the same commit.

## Implementation notes (as built)

- **Not lazy-loaded**: the SPA build is single-chunk by design (the hex-asset-name plugin rewrites index.html only), and the page adds ~6 KB gzip (157.8 / 300 KB) — code splitting would cost more than it saves.
- **Row click opens the detail page**, not the peek (the peek lives inside the Board route).
- **No virtualization** (hundreds of rows render fine; revisit at thousands).
- **Filtering is client-side** over one `GET /api/history` fetch (the endpoint also takes `status/theme/release/parent/q` for API users).
- The chart opens scrolled to "now" and re-anchors on zoom/range changes; idea-only tickets hide with the toggle off.
- Tests: `spa/tests/history.test.ts` (model), router/palette/feed additions, `spa/e2e/history.spec.ts` (hermetic spawned server; the fixture's histories are imported through `ticket sync`), `tests/api.rs` route test.
