## Result
New ticket suffixes use the 22 letters of the alphabet: 4 letters up to 342 tickets (deleted ones counted), 5 up to 1,605, 6 up to 7,529. Existing ids, parsers, aliases, and question, comment and asset ids are unchanged; nothing migrates. The previous installed binary read a project of 343 new ids. SPEC 0.9.83.

## Decisions
### MD_FMT_VERSION stays 35
34 goldens moved because the fixture ids are seeded: values, not shape, with the marker paragraph. Undo cost: low. Source: my call

## Left out
No word filter: four letters can spell something rude. ⌘K: a pasted list of only bare letters-only suffixes reads as words and is not looked up by id.

## Checked
`just check`, embeddings leg, e2e, e2e loop, perf. The perf leg's adopt-all failed once (55.5 s, ceiling 30 s) on a loaded machine; alternating runs of the previous commit and this one gave 50.6, 23.8, 19.3 s before and 20.4, 21.5, 21.0 s after, and the full leg then passed. `just mod-check` fails 1 of 3 tests, also without this change.
