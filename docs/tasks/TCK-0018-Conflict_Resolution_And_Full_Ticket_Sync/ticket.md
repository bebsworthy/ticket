---
id: TCK-0018
title: 'Conflict resolution and full `ticket sync`'
status: done
theme: mirror-sync
release: 2
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T15:04:12Z
closed: 2026-08-25T15:04:12Z
status_changed: 2026-08-25T15:04:12Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-25T15:04:12Z
revision: 74df4d84bfed2667
blocks: [TCK-0031]
related: []
parent:
---

# Description

The "ask to resolve" half of Q-003: when both the file and the DB changed,
Ticket never decides alone. This ticket delivers the conflict model (recomputed
on demand — no stale queue), the resolution flags `--keep-file` /
`--keep-db` (with id-prefixed path forms), the TTY diff picker, the
lost+found safety net for discarded hand-edits, and the full-audit
`ticket sync` that exits 0 only when the world is consistent (SPEC §5.2.1).

## Scope

- Conflict detection = drift + DB-side change (revision comparison).
- `ticket sync --keep-file <path>` force-import; `--keep-db <path>` guarded
  discard (hand-edit archived to `.ticket/lost+found/` first).
- Interactive per-conflict picker with a real file-vs-DB diff (TTY only).
- Full flow: audit → repair missing → auto-import drifted → resolve/list
  conflicts; exit 0/2/1; `--json` with suggested commands per conflict.

## Acceptance

- Both-sides-changed is always detected and never auto-resolved.
- `--keep-file` on an unparsable file: hard error, nothing applied;
  `--keep-db`: regenerated file written only after the lost+found copy lands.
- Non-TTY with remaining conflicts: exit 2 with copy-pasteable commands;
  TTY: picker with diff.
- Clean project: `ticket sync` exits 0 with a one-line summary.
