Merged to main in 27c174c.

- `spa/src/lib/plan.ts`: `planOrder` (where each ticket sits, transitive `after` sets) and `shownBlockers` (implied vs out of order, grouped by stream).
- `spa/src/routes/Plan.svelte`: compact rows wrap (title `flex: 1 1 0`, blockers on their own line); long stream names and assignees stay inside the card; the grid column is `min(16rem, 100%)`.
- Tests: `spa/tests/plan.test.ts`; `spa/e2e/plan.spec.ts` "plan blockers" at 320/375/1440 px (fails on the old CSS: title width 0).
- SPEC §7: entry 0.9.36 (below 0.9.37, TCK-ej25, which landed first).
