---
id: TCK-0063
title: Agent priming that survives compaction
status: backlog
theme: agent-integration
release:
priority: medium
created: 2026-08-28T09:14:53Z
modified: 2026-08-28T09:14:54Z
closed:
revision: 61f1db14c471b9a7
blocks: []
related: [TCK-0064]
---

# Description

Agents lose project context on compaction; ticket skill install is one-shot (SYNTHESIS #16; beads' highest-leverage idea: `bd prime` + SessionStart re-fire; backlog.md's managed instructions block).

**Add**: a managed, hash-checked AGENTS.md section (`ticket skill check` / `--update` drift handling) plus `ticket prime` — a ~1k-token brief (project map, ready queue, open-question count, conventions pointers) designed to be re-run by a SessionStart hook. Extends the existing skill/ pipeline.
