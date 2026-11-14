---
id: TCK-1354y
was: TCK-0107

title: 'Local-time stamps — show absolute times in the viewer''s timezone, not UTC'

status: done
closed: 2026-10-24T16:55:10Z
status_changed: 2026-10-24T16:55:10Z

theme: web-ui

release:

created: 2026-10-24T16:26:16Z

blocks: []

related: []

parent:

rank:
---

# Description

Absolute timestamps in the web UI render as UTC (`2026-08-24 18:00 UTC`), not in the viewer's local time.

Cause: `absoluteStamp` (`spa/src/lib/questions.ts`) never parses the date — it regex-slices the ISO wire string and appends the `UTC` label, so no timezone conversion can happen. Every caller inherits it: the card age tooltip (`Created … · updated …`), the question `revised <age>` tooltip, and any other absolute stamp built on it.

Fix: parse the ISO value and format it in the browser's local zone (`Intl.DateTimeFormat`, e.g. `2026-08-24 20:00` with the short zone name, or no zone label), falling back to the raw value when it does not parse. The wire format and storage stay UTC — display only.

Done when: tooltips and other absolute stamps show local time; unit tests pin the formatting under a fixed `TZ`; Playwright green.
