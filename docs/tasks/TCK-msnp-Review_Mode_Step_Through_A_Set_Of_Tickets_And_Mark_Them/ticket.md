---
id: TCK-msnp

title: 'Review mode — step through a set of tickets and mark them reviewed'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: web-ui

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-1re7, TCK-e19a]

parent:

rank: 6258688
---

# Description

## Why

With agents closing tickets, the human's job becomes reviewing what landed in `done` (and answering what's waiting). Going card by card from the board loses track of what has been checked.

## Source

ppm-lite IDEA-086 Sequential Issue Review Mode (`~/wip/ppm-lite/ideas/IDEA-086-sequential-issue-review-mode.md`) — next/prev with j/k, "3 of 18", mark reviewed; the issue-editor audit's "no next/previous inside the detail panel" finding in `~/wip/ppm-lite/docs/audits/ux/issue-editor/`.

## Rough implementation in ticket

- A review session over a scope (e.g. done since the last review, or a filter): the detail view with "n of N", `j`/`k` next/prev, `r` mark reviewed, `o` reopen to a status.
- "Reviewed" is a per-checkout DB-only stamp (like a last-viewed time), not ticket content; the board can filter "done, not reviewed".
- Can share plumbing with the triage mode ticket.

## Benefits

- **Human:** a finishable review pass over agent output.
- **Agent:** reviewed/unreviewed tells it which closes have been accepted.


## From TCK-1re7 (2026-11-24, q-0c4cwnn)
The implementation report ships without a "reviewed" mark; this ticket brings it. Settle here whether the mark is tied to the report's hash (stale when the report changes) and travels through git, so AI reviewers can use it, instead of the per-checkout stamp above.
