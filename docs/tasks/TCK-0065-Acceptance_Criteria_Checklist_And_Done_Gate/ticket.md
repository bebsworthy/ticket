---
id: TCK-0065
title: Acceptance criteria checklist and done gate
status: backlog
theme: core
release:
priority: medium
created: 2026-08-28T09:14:53Z
modified: 2026-08-28T09:14:54Z
closed:
revision: 1039d684e8018762
blocks: []
related: [TCK-0068]
---

# Description

"Agent done" is implicitly "accepted" today (SYNTHESIS #18; KaibanJS AWAITING_VALIDATION, backlog.md per-item criteria + project DoD — the biggest review-quality lever in the study).

Spec gains an optional `## Acceptance` checklist rendered with checkboxes on detail; moving to done is refused while boxes are unchecked (override via --force / UI confirm); optional project-level "definition of done" prepended to new specs.

**Contract note**: markdown format change ⇒ MD_FMT_VERSION + goldens move in the same diff; decide review-status vs question-linked gate via docs/QUESTIONS.md first.
