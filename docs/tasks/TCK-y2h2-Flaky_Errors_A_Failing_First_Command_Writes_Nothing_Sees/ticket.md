---
id: TCK-y2h2

title: 'Flaky: errors::a_failing_first_command_writes_nothing sees git temp files under load'

status: done
closed: 2026-11-16T17:13:57Z
status_changed: 2026-11-16T17:13:57Z

theme:

release:

created: 2026-11-16T15:26:08Z

blocks: []

related: []

parent:

rank:
---

# Description

Seen 2026-11-16 during TCK-hg07 gates: under full-suite load (`just check`), `tests/cli/errors.rs` `a_failing_first_command_writes_nothing` (TCK-5cra) failed on stray git temp files (`objects/bitmap-ref-tips_*`, `pack/tmp_*`, `objects/pack/.tmp-*-pack*`) appearing in its before/after snapshot. Passes alone and in `cargo test --test cli`.

## Root cause

Not the product. The test's own setup `common::commit_all` → `git commit`, which (git ≥ 2.29) ends by spawning `git maintenance run --auto --quiet --detach`. That detached child outlives the commit; occasionally (≈2% of commits here, git 2.54) its auto-gc decides to `git repack -d -l --cruft --write-midx`, which creates and later removes `pack/.tmp-<pid>-pack*`, `pack/tmp_*` and `objects/bitmap-ref-tips_*`. Under load the repack is still running when the test takes its before/after snapshots, so the diff shows its transient files. `GIT_TRACE` across a loaded loop: 5 repacks ⇔ 5 failures; the binary's own git children (`rev-parse`, `ls-files`, `config`) never spawn maintenance.

## Fix (spec)

- `tests/common/git.rs` `git_raw` — the one harness git runner — runs every git with `-c maintenance.auto=false -c gc.auto=0`, so harness git commands never leave a background maintenance/gc process writing into the test repository. Documented in the module docs.
- The snapshot in `errors.rs` stays unfiltered: every file under the world, `.git/` included, is still listed before and after, so a failing command that creates or removes a file in the repository still fails the test. No weakening of the guarantee.
- Product env untouched (the `World` env allowlist guard is unchanged): the binary's git children see the same config as before.

## Acceptance

- Reproduced before the fix: loop of the test binary under concurrent cli-suite load fails (seen 7/40, 5/30).
- After: the same loop, long (≥100 iterations under load), zero failures.
- `just check` green; perf leg green (tests/common changed).
