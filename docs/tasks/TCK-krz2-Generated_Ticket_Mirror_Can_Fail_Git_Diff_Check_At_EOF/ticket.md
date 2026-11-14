---
id: TCK-krz2
was: TCK-0040

title: Generated ticket mirror can fail git diff check at EOF

status: done
closed: 2026-08-27T21:01:12Z
status_changed: 2026-08-27T21:01:12Z

theme: mirror-sync

release:

created: 2026-08-27T18:47:38Z

blocks: []

related: []

parent:

rank:
---

# Description

Ticket-generated markdown mirrors can end with an extra blank line, causing `git diff --check` to report `new blank line at EOF` and block repositories that require clean patch whitespace.
