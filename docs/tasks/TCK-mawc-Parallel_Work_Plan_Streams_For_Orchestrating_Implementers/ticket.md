---
id: TCK-mawc
was: TCK-0138

title: Parallel work plan (streams) for orchestrating implementers

status: done
closed: 2026-11-14T05:35:39Z
status_changed: 2026-11-14T05:35:39Z

theme: agent-integration

release:

created: 2026-11-13T15:26:48Z

blocks: []

related: [TCK-6bqf, TCK-cnj4]

parent:

rank:
---

# Description

Let a main agent split the `todo` backlog into parallel **streams** for N implementers and orchestrate them, without touching tickets.

A **plan** is one disposable, reworkable object per project, modelled on CI jobs with `needs:`: a stream is an ordered list of tickets; streams declare which streams they come `after`. Streams with no `after` path between them run in parallel. The plan is an implementation-sequencing choice, not a material fact: it lives in the database only (no mirror, not in git) and can be replaced at any time.

Why not `blocks` or a per-ticket field: `blocks` records a dependency between pieces of work; it says nothing about which tickets touch the same area and should therefore be serialized. A per-ticket field is too rigid for a plan that is reworked often.
