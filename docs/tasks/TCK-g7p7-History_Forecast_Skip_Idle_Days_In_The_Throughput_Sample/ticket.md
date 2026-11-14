---
id: TCK-g7p7
was: TCK-0123

title: 'History forecast: skip idle days in the throughput sample'

status: done
closed: 2026-11-12T21:09:50Z
status_changed: 2026-11-12T21:09:50Z

theme:

release:

created: 2026-11-12T20:42:25Z

blocks: []

related: []

parent:

rank:
---

# Description

The History forecast sampled the last 30 calendar days with idle days counted as zero, so a pause stretched the projected clear dates (a pause over 30 days gave "Not enough history"). Sample the last 30 ACTIVE days instead — days with any recorded status change in the project, reaching back up to a year; an active day with no close still counts as zero.
