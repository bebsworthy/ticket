---
id: TCK-trx1

title: Structured review findings as anchored comments

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: agent-integration

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-1re7]

parent:

rank: 6717440
---

# Description

## Why

Agents doing code review produce findings (severity, file, lines, issue, fix) that end up as a chat message or a markdown file and are lost. Anchored comments on the ticket are the right home: resolvable, filterable, visible in the SPA.

## Source

ppm-lite phase workflow council review `~/wip/ppm-lite/skills/phase-execution-workflow/` — parallel expert agents return JSON findings `{id, severity P1/P2/P3, file, line range, principle, issue, consequence, fix}`, merged and deduplicated by file+range, written to COUNCIL-REVIEW.md; a phase can't close with a P1 open.

## Rough implementation in ticket

- A documented JSONL shape for `comment add` carrying severity and a code location (file:line) in the body or as optional fields; the SPA shows severity chips and filters.
- Optional: an advisory warning when a ticket moves to done with open P1 findings (same family as the parent warnings).
- Skill text: "post review findings to the ticket, one comment each".

## Benefits

- **Agent:** findings persist and can be resolved one by one across sessions.
- **Human:** sees review status on the ticket; nothing important hides in a scrollback.
