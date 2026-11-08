---
id: TCK-0017
title: Mirror auto-import
status: done
theme: mirror-sync
release: 2
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T14:50:00Z
closed: 2026-08-25T14:50:00Z
status_changed: 2026-08-25T14:50:00Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-25T14:50:00Z
revision: 4af4f768e58c05b8
blocks: [TCK-0018]
related: [TCK-0010]
parent:
---

# Description

The files→DB half of the sync engine (SPEC §5.2.1, Q-003 decision): when a mirror
file's hash differs from `mirror_state` and the DB hasn't changed since that file
was generated, the hand edit is parsed and applied (auto-import). Both sides
changed → conflict (TCK-0018). Importable surface is narrow by design: `ticket.md`
frontmatter + description, `spec.md` body. `questions.md` is never imported (Q-034).

## Scope

- Parsers: `ticket.md` (frontmatter split + strict YAML + `# Description` body),
  `spec.md` (full body).
- Diff-and-apply: compare parsed values to DB, apply changes with normal write
  pipeline (hashes, revision, FTS, re-anchoring hooks).
- Conflict detection (DB-side check via `mirror_state.ticket_revision` vs current
  ticket `revision`), deferring to TCK-0018 for resolution UX.
- Wire into `mirror::regenerate`'s pre-write guard (replaces M1's warn-only skip).

## Acceptance

- Hand edit of description in `ticket.md`, then any CLI op → edit imported
  (reported in output), file regenerated canonically (idempotent second run clean).
- Frontmatter edits (status/theme/release/title) import with full validation
  (invalid theme → import fails as conflict, original file preserved).
- DB-changed-too → no import, conflict recorded (M1 behavior until TCK-0018).
- Unparsable file → conflict, never overwritten; error names line/column.
- `revision` in frontmatter mismatches stored hash of body content → treated as
  stale-but-harmless (recomputed on import; frontmatter is never trusted as data).
