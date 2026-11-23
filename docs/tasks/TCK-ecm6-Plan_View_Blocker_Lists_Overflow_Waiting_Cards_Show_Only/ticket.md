---
id: TCK-ecm6

title: 'Plan view: blocker lists overflow waiting cards; show only blockers outside the plan order'

status: done
closed: 2026-11-23T10:20:49Z
status_changed: 2026-11-23T10:20:49Z

theme: web-ui

release:

created: 2026-11-23T09:30:16Z

blocks: []

related: [TCK-6bqf]

parent:

rank:

assignee: agent-plan-blockers
---

# Description

Found on LEG (2026-11-23, 23 streams) after TCK-6bqf:

- **Bug.** A compact row's `blocked by …` text never shrinks or wraps. With 4+ blockers (LEG-vatz, LEG-7gsc, LEG-ztev in s2-demo) the ticket title is squeezed to 0 px, the text runs outside the stream card, and at 375 px the page scrolls sideways (529 px wide). TCK-6bqf's e2e only had single-blocker data.
- **Noise.** 24 of the 27 blockers shown are already implied by the plan (an earlier ticket in the same stream, or a ticket in a stream it comes after, transitively). The 3 that are not — gaps in the plan — are invisible among them: LEG-ztev ← LEG-bgke (s2-markup), LEG-wffa (s2-lint); LEG-twsb ← LEG-tpmy (s2-ui-tests).

Agreed (chat, 2026-11-23): fix the overflow; hide the implied blockers and mark the others as not in plan order.

Acceptance:

- A row's title always keeps its line; blockers wrap on their own line inside the card. No sideways scroll at 375 px with long blocker lists, stream names and assignees.
- A blocker implied by the plan is not shown, except on a ticket in `doing` or the current ticket of a ready/active stream (an open blocker there matters now).
- Any other blocker is shown with where it sits (its stream, `later in this stream`, or `no stream`) and `not in plan order`.
- UI only: no API or CLI change.
