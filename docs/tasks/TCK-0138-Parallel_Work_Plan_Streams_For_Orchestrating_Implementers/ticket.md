---
id: TCK-0138
title: Parallel work plan (streams) for orchestrating implementers
status: backlog
theme: agent-integration
release:
created: 2026-11-13T15:26:48Z
modified: 2026-11-13T15:26:53Z
closed:
status_changed: 2026-11-13T15:26:48Z
history:
- backlog@2026-11-13T15:26:48Z
revision: c045c530273e5e25
blocks: []
related: [TCK-0127]
parent:
---

# Description

Let a main agent split the `todo` backlog into parallel **streams** for N implementers and orchestrate them, without touching tickets.

A **plan** is one disposable, reworkable object per project, modelled on CI jobs with `needs:`: a stream is an ordered list of tickets; streams declare which streams they come `after`. Streams with no `after` path between them run in parallel. The plan is an implementation-sequencing choice, not a material fact: it lives in the database only (no mirror, not in git) and can be replaced at any time.

Why not `blocks` or a per-ticket field: `blocks` records a dependency between pieces of work; it says nothing about which tickets touch the same area and should therefore be serialized. A per-ticket field is too rigid for a plan that is reworked often.
