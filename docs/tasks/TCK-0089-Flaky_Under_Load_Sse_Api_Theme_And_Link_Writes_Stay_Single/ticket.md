---
id: TCK-0089
title: 'Flaky under load: sse api_theme_and_link_writes_stay_single_events_with_fingerprints'
status: backlog
theme: quality
release:
created: 2026-09-09T17:44:45Z
modified: 2026-09-09T17:44:48Z
closed:
revision: 92fad2b7bf514b22
blocks: []
related: []
---

# Description

Failed once during a full-parallel `cargo test` run (SSE suite ran while other test binaries compiled), passed solo and in a subsequent full run. Same class as TCK-0075 (board e2e flake under load). Timing margins in the assertion may need widening, or the fingerprint sweep cadence in the test needs a sync point. Reproduce under artificial load before touching the test.
