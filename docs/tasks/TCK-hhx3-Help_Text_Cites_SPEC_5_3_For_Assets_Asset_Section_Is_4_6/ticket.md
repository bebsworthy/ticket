---
id: TCK-hhx3

title: 'Help text cites SPEC §5.3 for assets (asset section is §4.6)'

status: backlog
closed:
status_changed: 2026-11-14T17:17:23Z

theme: cli

release:

created: 2026-11-14T17:17:23Z

blocks: []

related: []

parent:

rank: 4784128
---

# Description

Found during TCK-c327. `ticket task <ID> --help` describes `asset` as "(SPEC §5.3)" and `assets.rs`/`mirror/assets.rs` headers say the same, but SPEC §5.3 is the project registry; assets are §4.6. Fixing the help is a frozen-contract change (help bytes, cli_tree pins).
