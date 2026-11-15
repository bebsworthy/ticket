---
id: TCK-18yy
was: TCK-0089

title: 'Flaky under load: sse api_theme_and_link_writes_stay_single_events_with_fingerprints'

status: backlog
closed:
status_changed: 2026-09-09T17:44:48Z

theme: quality

release:

created: 2026-09-09T17:44:45Z

blocks: []

related: [TCK-96sw]

parent:

rank: 5505024
---

# Description

Failed once during a full-parallel `cargo test` run (SSE suite ran while other test binaries compiled), passed solo and in a subsequent full run. Same class as TCK-50ds (board e2e flake under load). Timing margins in the assertion may need widening, or the fingerprint sweep cadence in the test needs a sync point. Reproduce under artificial load before touching the test.
