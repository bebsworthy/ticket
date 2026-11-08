---
id: TCK-0110
title: Collapsible board lanes
status: done
theme: web-ui
release:
created: 2026-10-29T21:57:33Z
modified: 2026-10-29T22:16:31Z
closed: 2026-10-29T22:16:31Z
status_changed: 2026-10-29T22:16:31Z
history:
- backlog@2026-10-29T21:57:33Z
- done@2026-10-29T22:16:31Z
revision: 058c57029d8ed27d
blocks: []
related: [TCK-0098]
parent:
---

# Description

Any open lane can be collapsed, not just the Closed group.

- Click a lane header (or use a keyboard toggle) to fold the lane into a narrow vertical rail, reusing the Closed rail's look: name and count, rotated.
- A collapsed rail stays a drop target. Dropping a card on it moves the card to that status.
- Remember the setting per project in localStorage, like `ticket.spa.board.<code>.closedExpanded`.
- Keyboard h/l skips collapsed lanes.

## Done when
- Collapsing `idea` gives its width to the other lanes.
- The setting survives a reload.
- Dropping onto a collapsed rail works.
- Playwright covers collapse, persistence and drop.
