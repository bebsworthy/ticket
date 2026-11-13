---
id: TCK-0132
title: 'Import links, mirror themes, honor tombstones'
status: backlog
theme: mirror-sync
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T16:17:53Z
closed:
status_changed: 2026-11-13T07:28:26Z
history:
- backlog@2026-11-13T07:28:26Z
revision: 37a19e5545f870c7
blocks: []
related: []
parent: TCK-0127
---

# Description

Three pieces of shared state are lost between clones:

- `blocks:`/`related:` are parsed but never imported or adopted. Import them like `parent:`: set semantics, validated, a bad ID is a conflict.
- Custom themes are DB-only, and adopting a ticket with an unknown theme conflicts. Mirror the registry as one file per theme, `<task_dir>/_themes/<slug>.toml`, imported before tickets.
- `deleted:` is ignored on adoption, so tombstoned tickets resurrect. Honor it on import and adoption; a purge must propagate rather than surface as `missing`.
