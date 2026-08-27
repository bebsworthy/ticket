---
id: TCK-0040
title: Generated ticket mirror can fail git diff check at EOF
status: backlog
theme:
release:
created: 2026-08-27T18:47:38Z
modified: 2026-08-27T18:48:16Z
closed:
revision: 063b1e7334427f9f
blocks: []
related: []
---

# Description

Ticket-generated markdown mirrors can end with an extra blank line, causing `git diff --check` to report `new blank line at EOF` and block repositories that require clean patch whitespace.
