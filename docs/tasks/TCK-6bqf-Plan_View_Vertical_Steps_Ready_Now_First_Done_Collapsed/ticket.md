---
id: TCK-6bqf

title: 'Plan view: vertical steps, Ready now first, done collapsed'

status: done
closed: 2026-11-19T20:28:13Z
status_changed: 2026-11-19T20:28:13Z

theme: web-ui

release:

created: 2026-11-19T20:19:54Z

blocks: []

related: [TCK-a1hx, TCK-ecm6, TCK-mawc, TCK-svpd]

parent:

rank:

assignee: Boyd
---

# Description

The Plan page (`/:code/plan`) is hard to read on a real plan. Reviewed on LEG (29 streams, 9 waves) on 2026-11-19:

- **It scrolls far right.** Waves sit side by side and each stream is a fixed 16rem column: the waves area is ~7,900 px wide in a 720 px viewport.
- **Done work hides the ready work.** Waves are topological layers only, so finished streams fill the first screen and the 7 ready streams are split between wave 1 and wave 7, with ~5,000 px of done columns between them.
- **"Waiting on" and "after" disagree.** "after" is the direct deps; "Waiting on" is the transitive not-done set (r-out: after r-tests, r-render, r-ids · waiting on r-tests, r-authoring, r-render, r-ids).
- **Unlabelled assignee.** `s1-platform` under a card is the assignee, but reads like a tag or stream name.
- **"Current" on waiting streams.** The accent bar marks the first open ticket of every stream, including ones that can't start, so it reads as "work on this now".

Agreed design: [Plan view redesign mockup (LEG data) — agreed 2026-11-19](assets/plan-view-vertical.html)

- Vertical layout: steps stack top to bottom; streams wrap in a grid (`auto-fill, minmax(16rem, 1fr)`). No horizontal scroll.
- Steps counted over unfinished streams only: **Ready now** (every ready/active stream) first, then **Then** groups for the waiting streams by remaining depth.
- Done streams fold into one closed **Done** block at the bottom (name + n/n each).
- One **after** list per stream: done deps dashed with ✓, open ones solid; the state pill just says Waiting.
- **Next** marker only on ready/active streams; waiting streams show compact one-line rows (id, title, blocker).
- Ready streams say what they unblock.
- The assignee carries a label.
- The summary line becomes chips, ready first.

Still read-only; no CLI or API change expected (layout can be derived from the existing `plan --json`).
