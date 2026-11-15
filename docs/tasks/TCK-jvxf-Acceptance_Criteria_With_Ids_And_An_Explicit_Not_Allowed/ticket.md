---
id: TCK-jvxf

title: 'Acceptance criteria with ids and an explicit "not allowed" list'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: core

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: [TCK-6n4p]

parent:

rank: 6651904
---

# Description

## Why

TCK-6n4p proposes an acceptance checklist and a done gate. ppm-lite's phase workflow adds two practices that make criteria checkable: every capability gets an id that tests reference, and every set must state what the user can NOT do.

## Source

ppm-lite phase workflow `~/wip/ppm-lite/skills/phase-execution-workflow/skills/run/SKILL.md` (BRD: functional capabilities FC-nnn with actor / precondition / action / response / error; mandatory "Not Allowed" entry; SPEC tests T-nnn linked to FCs) and its traceability gate `scripts/lib/pw.py verify-traceability` (exits 1 on an FC with no test).

## Rough implementation in ticket

- In the acceptance-criteria design: each criterion gets a short stable id (`AC-1`), and an optional "Not allowed" group.
- `ticket task <ID> check` (or the done gate) can verify each AC id appears in a linked test name or the close evidence (TCK-s19b), as a warning.
- The skill template asks agents to write the not-allowed list.

## Benefits

- **Agent:** clear, checkable definition of done; negative requirements stop scope creep.
- **Human:** reviews against a list instead of re-reading the spec.
