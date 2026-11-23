---
id: TCK-7msp

title: 'Flaky test: a_sigkilled_holder_frees_the_lock_immediately'

status: done
closed: 2026-11-23T16:24:18Z
status_changed: 2026-11-23T16:24:18Z

theme: mirror-sync

release:

created: 2026-11-23T15:52:55Z

blocks: []

related: []

parent:

rank:

assignee: Boyd
---

# Description

`crash::mirror_lock::a_sigkilled_holder_frees_the_lock_immediately`
(`crates/ticket/tests/crash/mirror_lock.rs`) fails in roughly 5% of runs,
mostly when the machine is busy. It was seen while landing TCK-s46e,
TCK-ej25, TCK-st5d and TCK-s5yr, none of which touched the mirror lock.

Find out which assertion fails, whether the test or the product is at fault,
and fix it without weakening what the test proves: a killed holder frees the
lock at once.

Done when the cause is recorded here and 200 repeated runs under load pass.
