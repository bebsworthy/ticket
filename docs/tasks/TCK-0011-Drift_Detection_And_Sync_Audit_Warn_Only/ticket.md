---
id: TCK-0011
title: 'Drift detection and sync audit (warn-only)'
status: done
theme: mirror-sync
release: 1
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T00:05:53Z
closed: 2026-08-25T00:05:53Z
status_changed: 2026-08-25T00:05:53Z
history:
- todo@2026-08-24T18:00:00Z
- done@2026-08-25T00:05:53Z
revision: 4cd15a08d3471c22
blocks: []
related: []
parent:
---

# Description

Safety against losing hand-edits in M1: every mirror write first compares the file's
current hash against `mirror_state`; a mismatch (hand edit) blocks regeneration
with a loud warning + exit code 2 instead of overwriting. `ticket sync` becomes a
read-only audit walking every ticket reporting clean / drifted / missing / extra
directories. Auto-import is explicitly M2 (TCK-0017) — M1 never destroys hand
edits, it refuses.

## Scope

- Pre-write guard in `mirror::regenerate` (hash compare, warn + skip + exit-2 path).
- `ticket sync` audit: per-ticket file checks + extra-dir detection
  (`task_dir` entries matching `ID-slug` pattern with no live ticket).
- `--json` audit report; non-zero exit while drift exists.

## Acceptance

- Hand-edited `ticket.md` survives any CLI mutation attempt; the mutation's DB
  write still commits, the warning names the file and suggests `ticket sync`.
- Audit classifies: clean, drifted (hash mismatch), missing (no dir), extra
  (orphan dir), unparsable-name dirs ignored (user's own files untouched).
- No file content is ever modified by `ticket sync` in M1.
