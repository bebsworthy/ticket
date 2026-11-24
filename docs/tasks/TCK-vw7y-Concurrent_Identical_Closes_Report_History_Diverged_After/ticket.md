---
id: TCK-vw7y

title: Concurrent identical closes report history diverged after the union merge folds them

status: done
closed: 2026-11-24T08:48:09Z
status_changed: 2026-11-24T08:48:09Z

theme: mirror-sync

release:

created: 2026-11-14T21:58:55Z

blocks: []

related: []

parent:

rank:
---

# Description

When both clones move the same ticket to done, the union-merged history.log folds repeated done entries to the earliest (SPEC §5.2.1 step 6), dropping the pulling clone's own entry. Its import then reports "history diverged" (exit 2) and needs `sync --keep-file`. The divergence check (history_verdict) should not count an entry the fold collapsed as missing. Found while implementing TCK-j36d; `both_clones_closing_one_ticket_converge_on_one_closed_stamp` in tests/history_log.rs documents the current workaround.
