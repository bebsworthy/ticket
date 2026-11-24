- `spa/src/lib/plan.ts`: `foldTickets`, `finishedLabel`, `streamOwner`, `ownerLabel`, `shownAssignee`.
- `spa/src/routes/Plan.svelte`: cards, rows and done lines as snippets; native `<details>` folds.
- Owner: the claimant, else the one assignee the tickets name, unless an open ticket is unassigned (the line would wrongly cover it).
- Folds and Done lines start open while the text filter is set; the Done block itself stays as it was.
- A fold is keyed by its stream, so it keeps its state through SSE refetches (e2e).
- SPEC 0.9.52 (§7 "Plan view and API").

- Cards share the row (`auto-fit`) up to 33rem: an uncapped lone card put the middle of its tickets under the peek drawer (caught by e2e).
