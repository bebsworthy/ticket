---
id: TCK-0013
title: 'Comments: model and CLI'
status: done
theme: comments-questions
release: 2
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T05:16:25Z
closed: 2026-08-25T05:16:25Z
status_changed: 2026-08-25T05:16:25Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-25T05:16:25Z
revision: 4f90fd4bf3893cb2
blocks: [TCK-0014]
related: [TCK-0026]
parent:
---

# Description

The comment system per SPEC §4.2: DB-only storage (never in mirror files — Q-034),
anchors on the rendered-source span (`target` desc|spec, document hash, `L-C`
range, quoted `src_text`), open/closed status, soft delete. CLI: `comment add`
(with anchor flags), `list`, `close`, `reopen`, `edit`, `remove`. Rendering lands
in `task show` (TCK-0009 contract grows a section).

## Scope

- Comment CRUD over the TCK-0002 schema; global comment counter for ids (`c-000123`).
- `comment add --target desc|spec --from L3-C1 --to L6-C270` with text on stdin.
- Anchor validation against current document (range sane, src extraction cross-check).
- `task show` renders `## Comments on description/spec` sections (open first,
  closed collapsed to a count); `--json` full arrays.

## Acceptance

- Adding a comment never changes desc/spec hashes and never touches mirror files
  (only `ticket.md`'s counts line? no — counts render at read time; no regen).
- Bad ranges (reversed, past EOF, L0/C0) rejected with the document's real bounds.
- close/reopen toggle status; edit rewrites text + date; remove soft-deletes
  (hidden everywhere, `--all` visible).
- Show renders anchor as `> quoted src_text` + comment body + `@<doc-hash>`.
