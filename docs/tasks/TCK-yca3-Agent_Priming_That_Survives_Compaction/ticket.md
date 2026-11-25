---
id: TCK-yca3
was: TCK-0063

title: Agent priming that survives compaction

status: idea
closed:
status_changed: 2026-11-24T08:30:34Z

theme: agent-integration

release:

created: 2026-08-28T09:14:53Z

blocks: []

related: [TCK-gabf, TCK-tdvj]

parent:

rank: 6848512
---

# Description

Agents lose project context on compaction; ticket skill install is one-shot (SYNTHESIS #16; beads' highest-leverage idea: `bd prime` + SessionStart re-fire; backlog.md's managed instructions block).

**Add**: a managed, hash-checked AGENTS.md section (`ticket skill check` / `--update` drift handling) plus `ticket prime` — a ~1k-token brief (project map, ready queue, open-question count, conventions pointers) designed to be re-run by a SessionStart hook. Extends the existing skill/ pipeline.


## Refresh 2026-11-14
One canonical agent-contract body rendered into the AGENTS.md managed block, the SessionStart hook output and `ticket prime`, so the three can't drift (kata). research/reports/SYNTHESIS.md §7 #7.
