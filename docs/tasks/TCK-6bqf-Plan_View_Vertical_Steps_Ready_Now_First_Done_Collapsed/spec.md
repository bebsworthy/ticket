Implemented in `spa/src/lib/plan.ts` (`planLayout`, `afterDeps`, `unblocks`, `startable`, `stateTitle`) and `spa/src/routes/Plan.svelte`; SPEC §7 0.9.34.

- Step of a waiting stream = `1 + max(step of its waiting_on streams)`, done streams ignored; step 0 = ready + active (active first, then most open tickets, then plan order).
- Done streams render inside a closed `<details>` as compact-row cards (not just chips, so their tickets stay reachable).
- No API change: the layout derives from `plan --json` (`waves` is no longer used by the page).
- Tests: `spa/tests/plan.test.ts` (layout, met deps, unblocks, done block, all-done), `spa/e2e/plan.spec.ts` (steps, tooltip, no sideways scroll, finishing a stream folds it into Done).
