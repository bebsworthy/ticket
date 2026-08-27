---
id: TCK-0040
title: Generated ticket mirror can fail git diff check at EOF
status: done
theme: mirror-sync
release:
priority: none
created: 2026-08-27T18:47:38Z
modified: 2026-08-27T21:01:12Z
closed: 2026-08-27T21:01:12Z
revision: f2bf631d03cc7265
blocks: []
related: []
---

# Description

Ticket-generated markdown mirrors can end with an extra blank line, causing `git diff --check` to report `new blank line at EOF` and block repositories that require clean patch whitespace.
