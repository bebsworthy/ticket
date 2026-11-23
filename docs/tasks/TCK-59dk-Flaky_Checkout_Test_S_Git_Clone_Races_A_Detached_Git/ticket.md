---
id: TCK-59dk

title: 'Flaky: checkout test''s git clone races a detached git maintenance repack'

status: done
closed: 2026-11-23T18:42:55Z
status_changed: 2026-11-23T18:42:55Z

theme: mirror-sync

release:

created: 2026-11-23T17:13:28Z

blocks: []

related: []

parent:

rank:
---

# Description

`cli` test `checkout::a_pull_touching_many_tickets_pauses_and_sync_imports_them`
failed once in `just check` (git 2.54) while landing TCK-r08t, which does not
touch this code. `git clone` in `crates/ticket/tests/cli/checkout.rs` died with
"failed to copy file to …/b/.git/objects/ff/…: No such file or directory".

TCK-y2h2 turned git's background maintenance off in `common/git.rs` only. The
git helpers of `checkout.rs`, `init_gitignore.rs`, `merge_driver.rs`,
`worktree.rs`, `claim.rs` and `seed_history.rs`, and `scripts/e2e-loop.sh`,
did not have the guard.

Done when the cause is recorded here as confirmed or not, no test git call
lacks the guard (git started by the binary under test included), and
`just check` and `cargo test --features embeddings` are green.
