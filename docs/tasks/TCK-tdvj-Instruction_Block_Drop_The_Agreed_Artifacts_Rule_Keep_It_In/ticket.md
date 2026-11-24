---
id: TCK-tdvj

title: 'Instruction block: drop the agreed-artifacts rule, keep it in the skill'

status: done
closed: 2026-11-24T13:35:32Z
status_changed: 2026-11-24T13:35:32Z

theme: agent-integration

release:

created: 2026-11-24T04:57:12Z

blocks: []

related: [TCK-5kha, TCK-yca3]

parent:

rank:
---

# Description

## Problem
TCK-5kha shipped with the default of its open question: the block that `ticket skill install` writes into AGENTS.md / CLAUDE.md carries the "attach agreed artifacts" sentence, in context in every session.

## Decided (2026-11-24)
Skill only (q-mpgmzpn on TCK-5kha). The rule stays in SKILL.md ("Agreed artifacts") and leaves the always-loaded block.

The known cost, from the question: the rule is then seen only when the skill is loaded, the gap that lost the TCK-7v8m mockup.
