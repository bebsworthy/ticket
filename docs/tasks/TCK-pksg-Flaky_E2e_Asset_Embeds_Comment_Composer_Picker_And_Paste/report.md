## Result
The test was right; the app had two bugs, both fixed. A live update mounted the comment thread's focus scope again (a prop of its popover read a fetched row), which moved the focus from a comment being edited to Dismiss: typed text went nowhere and Enter closed the thread with the edit. And a caret after an uploading file became a selection of its reference when the focus was elsewhere.

## Decisions
### Fixed at the prop, not with focus guards
Undo cost: low. Source: my call

## Left out
`AssetVersions.svelte` passes a fetched name to its popover the same way; not checked in the app.

## Checked
Under the same load: 8 of 460 failed before, 0 of 460 after. Deterministic tests for both bugs. `just check`, embeddings leg, e2e.
