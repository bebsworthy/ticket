---
id: TCK-0096
title: 'Comment popover reads "2026-08-27 ago" — '' ago'' appended to date-form ages'
status: done
theme: web-ui
release:
created: 2026-10-22T19:21:58Z
modified: 2026-10-22T20:34:13Z
closed: 2026-10-22T20:34:13Z
status_changed: 2026-10-22T20:34:13Z
history:
- todo@2026-10-22T19:21:58Z
- done@2026-10-22T20:34:13Z
revision: cc64116780d39413
blocks: []
related: [TCK-0099]
parent:
---

# Description

The anchored-comment popover header reads `2026-08-27 ago · desc`. `ageOf()` switches to a date-only string past a week (TCK-0059 rule), but `spa/src/components/CommentableDoc.svelte` (~line 502) unconditionally appends " ago".

## Expected

"3d ago" for recent ages, plain "2026-08-27" past a week — i.e. the suffix belongs to the relative form only. Worth moving the suffix into the age helper so no caller can repeat this.
