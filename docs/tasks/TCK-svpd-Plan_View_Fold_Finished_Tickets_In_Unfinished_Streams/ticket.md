---
id: TCK-svpd

title: 'Plan view: fold finished tickets in unfinished streams'

status: done
closed: 2026-11-24T06:11:58Z
status_changed: 2026-11-24T06:11:58Z

theme: web-ui

release:

created: 2026-11-24T06:00:51Z

blocks: []

related: [TCK-6bqf]

parent:

rank:

assignee: agent:claude for Boyd
---

# Description

On a real plan (LEG, 2026-11-24) a stream that is nearly done needs a lot of scrolling to reach its open work: `s2-leftovers` (15/16) shows its one open ticket about 1,680 px down, under 15 closed cards.

Agreed design: [Plan view mockup (LEG data): finished tickets folded, one line per done stream — agreed 2026-11-24](assets/plan-fold-finished.html)

![Screenshot of the agreed Plan view mockup, 2026-11-24](assets/plan-fold-finished.png)

- **Unfinished streams:** open tickets first; the finished ones fold under them into one line (`14 done · 1 canceled`), compact rows when opened.
- **Done block:** one line per stream (name, n/n, after), its tickets on a click. Opened, it was about 2,500 px of cards.
- **Assignee only when it differs:** 118 of LEG's 139 planned tickets repeat the stream's name or claimant. A stream says its owner once.
- **Cards keep their own height,** and a row with room left stretches its cards.
- **Chips:** streams first, so the other counts read as streams.

Web UI only.
