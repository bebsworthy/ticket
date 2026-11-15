---
id: TCK-18yy
was: TCK-0089

title: 'Flaky under load: sse api_theme_and_link_writes_stay_single_events_with_fingerprints'

status: done
closed: 2026-11-15T23:06:54Z
status_changed: 2026-11-15T23:06:54Z

theme: quality

release:

created: 2026-09-09T17:44:45Z

blocks: []

related: [TCK-96sw]

parent:

rank:
---

# Description

Failed once during a full-parallel `cargo test` run (SSE suite ran while other test binaries compiled), passed solo and in a subsequent full run. Same class as TCK-50ds (board e2e flake under load). Timing margins in the assertion may need widening, or the fingerprint sweep cadence in the test needs a sync point. Reproduce under artificial load before touching the test.


## Update (TCK-96sw, 2026-11-15)
This did not reproduce in about 350 runs under CPU and IO load: 192/192 isolated, plus every suite run. The hypothesis that a timed two-frame drain was behind it was wrong: those frames never existed. Both drains and both 700 ms absence windows are now the sentinel barrier, so a real duplicate now fails deterministically. Leaving this open for now. Close it if it stays quiet.
