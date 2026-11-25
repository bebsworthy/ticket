## Result
Commands that only read take the start of a ticket id (`map`, `TCK-map`): at least 3 characters, one a letter, one live ticket. Several matches are listed and refused. Writes refuse a part, change nothing, and name what it may mean. The HTTP API takes whole ids only. A test walks the command tree, so a new command has to say whether it reads. SPEC 0.9.85, markdown format 36 (help only).

## Decisions
### The start only, in this project only
As the palette, but stricter: 3 characters also after a written-out code. Undo cost: low. Source: my call

### A whole suffix wins
`mapk` is `TCK-mapk` even when `TCK-mapkz` exists. Undo cost: low. Source: my call

### A note on stderr
`note: map is TCK-mapk · Title`; stdout is the whole id's. Undo cost: low. Source: my call

## Checked
`just check`, embeddings leg, e2e, e2e-release, e2e loop, perf. Perf failed its adopt-all budget on a loaded machine before (HEAD too); the last full run passed 13 of 13. `similar` with a part is tested only for its error.
