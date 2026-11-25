---
id: TCK-6n4p
was: TCK-0065

title: Acceptance criteria checklist and done gate

status: idea
closed:
status_changed: 2026-10-29T21:20:20Z

theme: core

release:

created: 2026-08-28T09:14:53Z

blocks: []

related: [TCK-1re7, TCK-jvxf, TCK-s19b, TCK-y6yk]

parent:

rank: 6284902
---

# Description

"Agent done" is implicitly "accepted" today (SYNTHESIS #18; KaibanJS AWAITING_VALIDATION, backlog.md per-item criteria + project DoD — the biggest review-quality lever in the study).

Spec gains an optional `## Acceptance` checklist rendered with checkboxes on detail; moving to done is refused while boxes are unchecked (override via --force / UI confirm); optional project-level "definition of done" prepended to new specs.

**Contract note**: markdown format change ⇒ MD_FMT_VERSION + goldens move in the same diff; decide review-status vs question-linked gate via docs/QUESTIONS.md first.

## Merged from TCK-jvxf (backlog review 2026-11-24)
- Each criterion gets a short stable id (`AC-1`) that tests and the report (TCK-1re7) can reference; a check can warn about an id nothing references.
- An optional "Not allowed" group: what must NOT be possible. The skill asks agents to write it.

Source: ppm-lite phase workflow, `~/wip/ppm-lite/skills/phase-execution-workflow/skills/run/SKILL.md`; its gate is `scripts/lib/pw.py verify-traceability`.
