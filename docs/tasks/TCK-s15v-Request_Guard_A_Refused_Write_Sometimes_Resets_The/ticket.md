---
id: TCK-s15v

title: 'Request guard: a refused write sometimes resets the connection before the client reads the 403 (flaky test)'

status: done
closed: 2026-11-24T21:50:29Z
status_changed: 2026-11-24T21:50:29Z

theme: core

release:

created: 2026-11-24T12:11:14Z

blocks: []

related: []

parent:

rank:
---

# Description

## Problem
`guard::foreign_origin_writes_are_refused_and_write_nothing` (tests/server) fails about 1 run in 20 with "read reply: Connection reset by peer" (`cargo test --test server guard::`, 3 of 60 on 2026-11-24). Not related to any landed change; seen while verifying TCK-p3gf.

## Likely cause (not verified)
The guard (`server/guard.rs`) answers 403 without reading the request body and the connection closes with unread bytes, so the kernel sends a reset that can overtake the answer. A browser or `curl` would then see a network error instead of the 403 and its message. Loopback makes it rare.

## Done when
The cause is confirmed and fixed on the right side (the server drains a small body before refusing, or the test client tolerates it if the server is right), and `cargo test --test server guard::` passes 200 times in a row.
