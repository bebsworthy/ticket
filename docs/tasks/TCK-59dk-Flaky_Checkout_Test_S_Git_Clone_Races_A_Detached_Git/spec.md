## Cause: confirmed

`git commit` ends by spawning `git maintenance run --auto --quiet --detach`.
When that decides to repack (`git repack -d -l --cruft --write-midx`), it
deletes the loose objects it packed. `git clone` of a local path copies the
object files one by one, so an object deleted under the copy kills it.

- The test under load, with `GIT_TRACE` on every git (git 2.54, 12 cores, 10
  runs at a time): 2 of 120 runs failed with the reported error. Both had a
  repack running at that moment. 14 of the 120 runs repacked at all.
- Plain git without any test code, commit 100 small files and clone at once:
  17 of 150 clones failed with the same error.
- Same, `maintenance.auto=false` and `gc.auto=0`: 0 repacks, 0 of 150 failed.

The product is not involved: its own git children (`config`, `merge-file`)
never spawn maintenance.

## Fix

- The settings are in the test world, not in a helper. `common::World` writes
  `<root>/gitconfig` and every world child gets it as `GIT_CONFIG_GLOBAL`
  (was `/dev/null`). It reaches every git below that child: a suite's own
  helper, a script, the `ticket` binary.
- A file rather than `-c` or `GIT_CONFIG_COUNT`: git drops both for the
  `receive-pack` of a local push, which then spawned maintenance in the
  bare origin. Traced; the file covers it. The `-c` flags in `common/git.rs`
  are gone.
- `seed_history.rs` ran its git and python outside any world. It uses one now.
- `scripts/e2e-loop.sh` sets the same config (it pushes to a bare origin and
  clones it).
- Guards in `tests/cli/exec.rs`: a trace of commit, push, fetch and merge in a
  world shows no maintenance, gc or repack; no suite outside `common/` starts
  git itself.

Unit tests in `src/` (`mirror/git.rs`) only run `init`, `add` and `rev-parse`,
and the Playwright worlds are not git repositories; neither spawns
maintenance, so they are unchanged.

## Verified

- The failing test, same loop and load: 0 of 120 runs failed, 0 maintenance
  spawned (4 per run before).
- The whole suite with every git traced (4729 git runs): no maintenance, gc
  or repack. The new guard test fails when the world's config is empty.
- `just check` (1329 tests), `cargo test --features embeddings` (1368 tests)
  and `scripts/e2e-loop.sh` are green.
- Perf leg: 10 of 11 green. `perf_adopt_all_under_budget` missed its 30 s
  ceiling (34.9 s) on a machine with load 12–35 from other work. It is not
  this change: in paired runs the old `GIT_CONFIG_GLOBAL=/dev/null` took
  22–75 s and the new config 30–61 s at equal CPU time, the command starts at
  most 4 git processes, and one git takes about 20 ms with either config.
  Not seen green on an idle machine.
