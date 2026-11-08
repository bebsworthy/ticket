---
id: TCK-0012
title: 'Skill install (local)'
status: done
theme: agent-integration
release: 1
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T00:42:15Z
closed: 2026-08-25T00:42:15Z
status_changed: 2026-08-25T00:42:15Z
history:
- todo@2026-08-24T18:00:00Z
- done@2026-08-25T00:42:15Z
revision: 286a9ff9481c46b2
blocks: []
related: []
parent:
---

# Description

`ticket skill install` writes the agent-facing SKILL.md (embedded in the binary) and
appends the delimited usage block to `AGENTS.md` and/or `CLAUDE.md` (SPEC §8–9).
Local install only — marketplace postponed (Q-029). TTY-gated prompts, full flag
coverage for non-interactive use (Q-023), and the "skill not installed" hint exit
path.

## Scope

- Embedded SKILL.md authored from SPEC §6 (command tree, markdown contract,
  question-loop etiquette, `--json` escape hatch, drift/exit-code semantics).
- `--agent zcode|claude|cursor|all`, `--instructions agents|claude|both|none`,
  `--yes`; auto-detection when flags omitted (TTY prompt / best guess).
- Idempotent delimited block replacement in instruction files; detection helper
  ("is the skill installed?") powering the exit-2 hint.

## Acceptance

- Running twice changes nothing the second time (block replaced, not duplicated).
- Non-TTY with full flags completes with zero prompts; without flags picks sane
  defaults and says what it did.
- Instruction-file edits touch only the delimited block; unrelated content is
  byte-preserved.
- SKILL.md content reviewed against SPEC §6 wording (single source: generate the
  command-list section from the clap tree at build time or keep hand-synced with a
  test asserting they match).
