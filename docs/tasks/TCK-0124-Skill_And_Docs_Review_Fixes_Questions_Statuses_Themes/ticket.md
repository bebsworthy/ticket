---
id: TCK-0124
title: 'Skill and docs review fixes: questions, statuses, themes, comments, update fields'
status: done
theme:
release:
created: 2026-11-12T21:21:50Z
modified: 2026-11-12T21:34:03Z
closed: 2026-11-12T21:34:03Z
status_changed: 2026-11-12T21:34:03Z
history:
- doing@2026-11-12T21:21:50Z
- done@2026-11-12T21:34:03Z
revision: 8d2f6f2bd6b751dd
blocks: []
related: []
parent:
---

# Description

A review of the built-in skill against the live CLI (2026-11-12) found errors and gaps that mislead agents. Fix them, plus the doc errors found alongside.

## Skill (crates/ticket/src/skill/SKILL.md)

- Questions are read with `question list`, not `task <ID>` (show prints only counts).
- Exit 2 is not raised by open questions; non-TTY `edit` is a documented exit 2.
- Show a JSONL `question add` line — suggestions are `{"text": …}` objects.
- List the six statuses (lowercase); themes must exist before `--theme`.
- Comments loop: read `comment list --status open`, close when handled.
- Description vs spec; `brief`, `search`; never `delete --purge`, never `edit`.

## Docs / CLI text

- ARCHITECTURE: no `task <ID> chain` command; open questions do not exit 2.
- SPEC §6 agent loop uses `"Doing"` (rejected — statuses are lowercase).
- `task <ID> update --help` and the unknown-field error name the accepted fields.
- `task --help` per-ticket summary lists `desc [get|set|append]`.
