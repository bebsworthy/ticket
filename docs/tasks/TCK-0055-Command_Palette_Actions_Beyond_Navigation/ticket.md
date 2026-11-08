---
id: TCK-0055
title: 'Command palette: actions beyond navigation'
status: done
theme: web-ui
release:
created: 2026-08-28T09:14:37Z
modified: 2026-08-28T16:18:01Z
closed: 2026-08-28T16:18:01Z
status_changed: 2026-08-28T16:18:01Z
history:
- backlog@2026-08-28T09:14:37Z
- done@2026-08-28T16:18:01Z
revision: bae6d052820213f8
blocks: []
related: []
parent:
---

# Description

The cmd-K palette navigates (5 destinations + fuzzy ticket jump) but cannot act (audit F6). Linear's palette creates, edits, and sets properties.

**Add** over existing APIs: copy ID / copy URL, fuzzy project switch, filter board by theme/release, set status/priority of the selected card, "new question on <current ticket>", and full-text jump — /api/search (FTS5) exists but the SPA never calls it; falling back to body search closes the title-only-search gap (audit J9).
