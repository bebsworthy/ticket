---
id: TCK-0128
title: Hash ticket IDs with one-shot migration
status: done
theme: storage
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T21:45:46Z
closed: 2026-11-13T21:45:46Z
status_changed: 2026-11-13T21:45:46Z
history:
- backlog@2026-11-13T07:28:26Z
- doing@2026-11-13T20:34:03Z
- done@2026-11-13T21:45:46Z
revision: c8cccd58fc3ad1ea
blocks: [TCK-0129, TCK-0130, TCK-0131, TCK-0132, TCK-0133, TCK-0134, TCK-0135, TCK-0137]
related: []
parent: TCK-0127
---

# Description

Replace per-checkout sequential IDs, which collide across clones and branches, with short hash IDs, and migrate every registered project once.

- **Format:** `<SHORTCODE>-` plus 4 lowercase Crockford base32 characters. The length grows with project size (birthday bound, as in beads). New IDs are random; migrated IDs are derived deterministically from shortcode and old ID, so re-runs and two clones of one repo agree.
- **Aliases:** a permanent old→new table (schema bump), mirrored as a `was: TCK-0042` frontmatter line. Old IDs resolve everywhere (`ticket task TCK-0042`); commit messages, CHANGELOG and docs stay decodable and are not rewritten.
- **Rewrite:** directory names; frontmatter `id`/`parent`/`blocks`/`related`; `_board.md`; ID mentions in descriptions, specs, comments and questions; every ID-keyed table (links, parents, comments, questions, assets, mirror_state, embeddings, FTS), all through the store helpers.
- **Ordering:** `num` tie-breaks (list, board, `next`) move to `created_at`.
- **Command:** an explicit `ticket migrate ids` over every registry project. It backs up `.ticket/` first, refuses a dirty working tree, and makes one commit per repo. It is removable in a later release.
- **Contracts:** SPEC ID rule, goldens and `MD_FMT_VERSION` move together.
- Supersedes TCK-0103's manual renumbering.
