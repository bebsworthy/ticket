## Cause

The failing assertion is the one right after SIGKILL and `wait()`:
`assert!(lock_is_free(&w), "the kernel released A's flock")`. The test is at
fault; the product does not leak the lock.

- The test took "the lock file names A's pid" for "A is parked in the hold
  hook". Those lines are written right after acquiring. After them, still
  under the lock, `update` calls `stamp_actor`, which runs
  `git config --get user.name`.
- Between that child's fork and its exec it has a copy of the lock's
  descriptor. A killed in that window leaves the lock with the child until
  it execs (the descriptor is close-on-exec).

## Evidence (12 cores, 16–24 busy loops)

| probe | lock still held after kill + wait |
|---|---|
| the test suite, `crash mirror_lock::` | 1 of 60 runs, at that assertion |
| one process, no sibling tests: kill as soon as the holder lines appear | 6 of 300, and 12 of 500 (freed within 0.1–4.4 ms in those looked at) |
| same, `TICKET_ACTOR` set (no git child) | 0 of 300 |
| same, kill 400 ms later (git is done) | 0 of 150 |
| kill while a git stand-in is running (after exec) | free, and the child has no lock descriptor |

So it is not a sibling test's fork (it fails without siblings), and it is
the actor lookup's git child (it goes away without one).

## Fix

- The hold hook creates the file named by
  `TICKET_TEST_HOLD_MIRROR_LOCK_PARKED` when it is reached; the tests wait for
  that (`spawn_parked_holder`) instead of the holder lines. The assertion
  stays a single immediate try, no retry.
- The old race could also have caught a descriptor leaked past exec, which a
  parked holder cannot show. A new test covers it directly: a holder killed
  while its git child runs frees the lock. It fails when close-on-exec is
  removed from the descriptor (checked).
- `docs/CONVENTIONS.md`, Mirror lock rule 4, has the gotcha.


## Verified

`crash mirror_lock::` under 24 busy loops on 12 cores: 1 of 60 failed before,
0 of 200 after. `just check` (1327 tests) and
`cargo test --features embeddings` (1366 tests) are green.
