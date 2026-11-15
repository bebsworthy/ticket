---
id: TCK-hwf2

title: 'Ideas routine — a scheduled agent that files deduplicated idea tickets'

status: idea
closed:
status_changed: 2026-11-14T21:45:52Z

theme: agent-integration

release:

created: 2026-11-14T21:45:52Z

blocks: []

related: []

parent:

rank: 6586368
---

# Description

## Why

ppm-lite ran an autonomous "ideas" agent daily for a month and produced 105 well-formed ideas. Its weak point was storing them as loose files with a hand-maintained index, which drifted (IDEA-036–075 missing from the README). ticket is the natural home: `idea` status, themes, similar-ticket dedup, and the human's triage loop.

## Source

`~/wip/ppm-lite/ideas_auto.prompt.md` (role, phases, write-scope limited to `ideas/`, exactly 5 ideas per wake), `~/wip/ppm-lite/ideas/process.md` (self-maintained process: uniqueness check, semantic-difference check, surface-diversity guard), `~/wip/ppm-lite/ideas/notes/sources.md` (URL ledger with relevance score and revisit period), `notes/memory.md` (rejected/deferred ideas). A similar URL ledger exists for phase research: `docs/research/technical/research-log.md`.

## Rough implementation in ticket

- A documented recipe in the skill (not binary code): a scheduled agent audits the repo and open tickets, researches, then files N `idea` tickets with problem / mechanism / source / rough implementation, running `ticket similar` before each to avoid duplicates.
- Its memory (sources ledger, rejected ideas) lives as assets or a description on one long-lived "ideas routine" ticket instead of loose files.
- The human triages with triage mode; rejections are canceled tickets the agent can read next time.

## Benefits

- **Human:** a steady stream of researched ideas that land where they're already reviewed.
- **Agent:** a pattern for any recurring autonomous research job with dedup and memory built in.
