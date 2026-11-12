---
id: TCK-0123
title: 'History forecast: skip idle days in the throughput sample'
status: done
theme:
release:
created: 2026-11-12T20:42:25Z
modified: 2026-11-12T21:09:50Z
closed: 2026-11-12T21:09:50Z
status_changed: 2026-11-12T21:09:50Z
history:
- todo@2026-11-12T20:42:25Z
- done@2026-11-12T21:09:50Z
revision: 4ccbdcaef0724bdf
blocks: []
related: []
parent:
---

# Description

The History forecast sampled the last 30 calendar days with idle days counted as zero, so a pause stretched the projected clear dates (a pause over 30 days gave "Not enough history"). Sample the last 30 ACTIVE days instead — days with any recorded status change in the project, reaching back up to a year; an active day with no close still counts as zero.
