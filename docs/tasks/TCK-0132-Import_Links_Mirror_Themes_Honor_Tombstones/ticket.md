---
id: TCK-0132
title: 'Import links, mirror themes, honor tombstones'
status: backlog
theme: mirror-sync
release:
created: 2026-11-13T07:28:26Z
modified: 2026-11-13T10:43:16Z
closed:
status_changed: 2026-11-13T07:28:26Z
history:
- backlog@2026-11-13T07:28:26Z
revision: 4b8dca2577de25a0
blocks: []
related: []
parent: TCK-0127
---

# Description

Three pieces of shared state are lost between clones:

- `blocks:`/`related:` are parsed but never imported or adopted. Import them like `parent:`: set semantics, validated, a bad ID is a conflict.
- Custom themes are DB-only, and adopting a ticket with an unknown theme conflicts. Mirror the registry to `<task_dir>/_themes.toml`, import it before tickets.
- `deleted:` is ignored on adoption, so tombstoned tickets resurrect. Honor it on import and adoption; a purge must propagate rather than surface as `missing`.
