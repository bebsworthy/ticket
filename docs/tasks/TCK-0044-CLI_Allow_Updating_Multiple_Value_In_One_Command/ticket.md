---
id: TCK-0044
title: CLI allow updating multiple value in one command
status: idea
theme: cli
release:
created: 2026-08-27T19:07:36Z
modified: 2026-08-27T19:10:26Z
closed:
revision: 41c6a0f897acb6a7
blocks: []
related: [TCK-0056]
---

# Description

Currently the CLI has move and priority but updating both requires calling the CLI twice

A better cli would allow updating all fields at once

Maybe `ticket xxx-0001 set status=xxx priority=zzzz` or which shortcut `ticket xxx-00001 set s=XXXX p=YYYYY`
