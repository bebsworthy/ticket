---
id: TCK-0052
title: Empty-state invitations for fresh tickets
status: done
theme: web-ui
release:
created: 2026-08-28T09:14:20Z
modified: 2026-08-28T12:13:50Z
closed: 2026-08-28T12:13:50Z
status_changed: 2026-08-28T12:13:50Z
history:
- todo@2026-08-28T09:14:20Z
- done@2026-08-28T12:13:50Z
revision: 7d7d82e5fe3688ab
blocks: []
related: []
parent:
---

# Description

A brand-new ticket's detail page is an empty bordered box ("0 lines"), the meta line reads "0 open comments 0 open questions", and a Questions (0) tab is shown (audit F5). Empty states elsewhere (questions inbox) are exemplary — the detail page should teach the same way.

**Fix**: description empty state with an invitation ("what does done look like? — Edit, or ticket task <ID> desc set"); hide zero-count meta chips; soften/hide the zero questions tab.
