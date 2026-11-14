---
id: TCK-7t5y
was: TCK-0052

title: Empty-state invitations for fresh tickets

status: done
closed: 2026-08-28T12:13:50Z
status_changed: 2026-08-28T12:13:50Z

theme: web-ui

release:

created: 2026-08-28T09:14:20Z

blocks: []

related: []

parent:

rank:
---

# Description

A brand-new ticket's detail page is an empty bordered box ("0 lines"), the meta line reads "0 open comments 0 open questions", and a Questions (0) tab is shown (audit F5). Empty states elsewhere (questions inbox) are exemplary — the detail page should teach the same way.

**Fix**: description empty state with an invitation ("what does done look like? — Edit, or ticket task <ID> desc set"); hide zero-count meta chips; soften/hide the zero questions tab.
