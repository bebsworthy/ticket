---
id: TCK-9kq8

title: Reason required when overriding a gate

status: canceled
closed: 2026-11-24T04:23:53Z
status_changed: 2026-11-24T04:23:53Z

theme: core

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-8aa8, TCK-ma7j, TCK-s19b]

parent:

rank:
---

# Description

## Why

Several advisory rules exist or are planned (definition of ready, open blockers, parent mismatch, done gate). When an agent goes ahead anyway, the reason is lost. Capturing it at the moment of change makes overrides reviewable instead of silent.

## Source

ppm-lite IDEA-010 Ready-to-Start Quality Gate (override requires a logged reason), IDEA-095 Baseline Variance and Slip Reason (structured reasons, filterable), IDEA-050 (guard decisions logged), IDEA-083 Completion Signoff Check — `~/wip/ppm-lite/ideas/`.

## Rough implementation in ticket

- An optional `--reason "…"` on `move` / `update` / `claim` that records a comment (or a status-history annotation) tied to the transition.
- When a gate warning fires and no reason was given, the warning suggests re-running with `--reason`; never blocks.
- SPA: the warning toast offers "Add reason".

## Benefits

- **Human:** sees why rules were bypassed, in the ticket's history.
- **Agent:** the reason is there for the next agent instead of being rediscovered.

## Closed in the backlog review, 2026-11-24
Merged into TCK-s19b: the reason is a note on the status change, like close evidence.
