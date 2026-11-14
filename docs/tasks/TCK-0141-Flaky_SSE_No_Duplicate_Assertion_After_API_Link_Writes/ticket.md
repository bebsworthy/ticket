---
id: TCK-0141
title: Flaky SSE no-duplicate assertion after API link writes under load
status: todo
theme: mirror-sync
release:
created: 2026-11-14T05:35:50Z
modified: 2026-11-14T05:35:52Z
closed:
status_changed: 2026-11-14T05:35:50Z
history:
- todo@2026-11-14T05:35:50Z
revision: 89e0a09a14872e29
blocks: []
related: [TCK-0134]
parent:
---

# Description

`sse::api_theme_and_link_writes_stay_single_events_with_fingerprints` failed once during a full `cargo test --features embeddings` run (while TCK-0138 was being verified): an extra frame arrived within 700 ms after the two in-process `link` events. It did not reproduce in 8 solo runs, 4 runs under parallel load, or the next full-suite run.

- Suspects: the TCK-0134 watcher (task-dir mtime / HEAD fingerprint tick seeing the link regeneration) or the TCK-0138 plan fingerprint emitting a synthetic frame.
- The assertion now prints the unexpected frame (commit 5c09f33); capture it on the next failure, then fix the dedupe.
