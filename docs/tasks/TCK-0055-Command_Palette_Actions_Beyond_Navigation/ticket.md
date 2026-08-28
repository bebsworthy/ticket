---
id: TCK-0055
title: 'Command palette: actions beyond navigation'
status: done
theme: web-ui
release:
priority: high
created: 2026-08-28T09:14:37Z
modified: 2026-08-28T16:18:01Z
closed: 2026-08-28T16:18:01Z
revision: a47537679f80118e
blocks: []
related: []
---

# Description

The cmd-K palette navigates (5 destinations + fuzzy ticket jump) but cannot act (audit F6). Linear's palette creates, edits, and sets properties.

**Add** over existing APIs: copy ID / copy URL, fuzzy project switch, filter board by theme/release, set status/priority of the selected card, "new question on <current ticket>", and full-text jump — /api/search (FTS5) exists but the SPA never calls it; falling back to body search closes the title-only-search gap (audit J9).
