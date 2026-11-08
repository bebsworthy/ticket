---
id: TCK-0010
title: 'Mirror generation (one-way)'
status: done
theme: mirror-sync
release: 1
created: 2026-08-24T18:00:00Z
modified: 2026-08-24T23:37:10Z
closed: 2026-08-24T23:37:10Z
status_changed: 2026-08-24T23:37:10Z
history:
- todo@2026-08-24T18:00:00Z
- done@2026-08-24T23:37:10Z
revision: 5bfbfb6a3ce57cf8
blocks: [TCK-0011, TCK-0017]
related: [TCK-0017]
parent:
---

# Description

The DB→files half of the mirror (SPEC §5.2): render `ticket.md`, `spec.md`,
`questions.md` into `<task_dir>/<ID>-<slug>/`, write atomically, record file hashes
in `mirror_state`, name directories `<ID>-<title_slug>`, and **auto-rename on title
change** (`git mv` inside git repos, plain rename otherwise — Q-017). Wired as the
post-commit hook of every ticket write.

## Scope

- Renderers for the three files (questions.md renders "no questions" until M2).
- Atomic writes (temp file in the target dir + rename).
- Slug function + rename logic with git detection.
- `mirror_state` bookkeeping; regen of exactly the affected ticket's dir.
- Soft-deleted tickets keep their directory with `deleted:` in frontmatter.

## Acceptance

- After any mutation, mirror files match the rendering of DB state byte-for-byte.
- Title change renames the dir (git mv when `.git` present at project root).
- A crash between DB commit and mirror write leaves old files + mismatching
  `mirror_state` — detectable by TCK-0011, no partial files ever visible.
- No mirror writes for purge (dir removed), none for project-level ops.
