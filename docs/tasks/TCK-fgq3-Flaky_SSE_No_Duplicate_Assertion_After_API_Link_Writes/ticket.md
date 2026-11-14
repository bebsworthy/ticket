---
id: TCK-fgq3
was: TCK-0141

title: Flaky SSE no-duplicate assertion after API link writes under load

status: done
closed: 2026-11-14T22:47:57Z
status_changed: 2026-11-14T22:47:57Z

theme: mirror-sync

release:

created: 2026-11-14T05:35:50Z

blocks: []

related: [TCK-7mwg]

parent:

rank:
---

# Description

`sse::api_theme_and_link_writes_stay_single_events_with_fingerprints` failed once during a full `cargo test --features embeddings` run (while TCK-mawc was being verified): an extra frame arrived within 700 ms after the two in-process `link` events. It did not reproduce in 8 solo runs, 4 runs under parallel load, or the next full-suite run.

- Suspects: the TCK-7mwg watcher (task-dir mtime / HEAD fingerprint tick seeing the link regeneration) or the TCK-mawc plan fingerprint emitting a synthetic frame.
- The assertion now prints the unexpected frame (commit 5c09f33); capture it on the next failure, then fix the dedupe.


## Another instance (2026-11-14, TCK-7ev9 gate run)
`tests/sse.rs:1320` `rapid_same_ticket_question_bursts_announce_every_op` — "the loop burst may not echo" — failed once in the `--features embeddings` full run under load; 5/5 passes in isolation, full sse suite green on rerun. Same timing family; cover it in the fix.
