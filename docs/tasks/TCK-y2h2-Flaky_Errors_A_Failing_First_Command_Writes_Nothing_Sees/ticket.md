---
id: TCK-y2h2

title: 'Flaky: errors::a_failing_first_command_writes_nothing sees git temp files under load'

status: backlog
closed:
status_changed: 2026-11-16T15:26:08Z

theme:

release:

created: 2026-11-16T15:26:08Z

blocks: []

related: []

parent:

rank: 5767168
---

# Description

Seen 2026-11-16 during TCK-hg07 gates: under full-suite load (`just check`), `tests/cli/errors.rs` `a_failing_first_command_writes_nothing` (TCK-5cra) failed on stray git temp files (`objects/bitmap-ref-tips_*`, `pack/tmp_*`) appearing in its snapshot. Passes alone and in `cargo test --test cli`. Likely the snapshot includes `.git/` internals that background git maintenance touches; exclude git temp/pack files from the snapshot or snapshot only ticket-owned paths.
