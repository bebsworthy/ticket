## Result
The read view (`.docview`) has a background: a new token `--tk-doc`, white (`--tk-surface`) in light mode and the page colour (`--tk-bg`) in dark mode, as before.

## Decisions
### A token of its own
`--tk-surface` alone would have lightened the box in dark mode. Undo cost: low. Source: my call

### The report too
Same box, so it changes with the description and the spec. Source: my call

## Checked
`editor.spec.ts`: page and drawer, three documents, light and dark. Screenshots looked at: report read view light and dark on desktop, light on phone, with a comment highlight. Dark code blocks and diagrams were not looked at; their styles are untouched.
