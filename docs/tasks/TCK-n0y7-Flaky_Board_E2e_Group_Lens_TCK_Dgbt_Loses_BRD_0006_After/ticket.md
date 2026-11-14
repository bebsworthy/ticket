---
id: TCK-n0y7
was: TCK-0073

title: 'Flaky board e2e — group lens (TCK-dgbt) loses BRD-0006 after the CLI move-back tail'

status: done
closed: 2026-08-29T08:39:05Z
status_changed: 2026-08-29T08:39:05Z

theme:

release:

created: 2026-08-28T22:06:45Z

blocks: []

related: []

parent:

rank:
---

# Description

Surfaced during the TCK-3fbb verification pass (2026-08-28): the board
e2e test "group lens (TCK-dgbt)" in `spa/e2e/board.spec.ts` fails
intermittently — BRD-0006 is not visible in the todo column after the
test's CLI move-back tail.

**Pre-existing, not a TCK-3fbb regression** (adjudicated with serial
repetitions on both trees):

- TCK-3fbb feature tree, full serial board runs: **4 fail / 1 pass** (5 runs).
- Untouched `HEAD` worktree (git worktree, `npm ci`, same command):
  **4 fail / 0 pass** (4 runs) — same failure signature.

**Known artifacts, not signals** (measured, don't chase these):

- Isolated `-g "group lens" --repeat-each=5` fails 5/5 on BOTH trees:
  the test depends on earlier serial tests minting BRD-0006, so an
  isolated run fails its first assert against the pristine fixture.
- Repeat-mode runs also show localStorage pollution (`sort=created`
  persists into later repeats → columns-order / detail-sidebar failures
  that never appear in single full runs).

**Fix direction**: make the test own its fixture (mint/move BRD-0006
inside the test instead of depending on serial predecessors) and/or
reset localStorage between specs. Must not weaken the user-facing
assertion (grouped lens shows the ticket in the right group).

**Sizing**: S — one e2e test + maybe a playwright fixture tweak.
