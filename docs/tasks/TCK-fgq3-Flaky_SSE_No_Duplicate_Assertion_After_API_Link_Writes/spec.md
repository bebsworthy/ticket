# Flaky SSE no-duplicate assertion after API link writes

## Problem

`sse::api_theme_and_link_writes_stay_single_events_with_fingerprints`
(`crates/ticket/tests/sse.rs:2192`) fails now and then: an extra frame
arrives within 700 ms after the two in-process `link` events
(`sse.rs:2236-2240`). Seen once in a full `cargo test --features embeddings`
run. It did not show up in solo runs. No failing frame was ever captured.

The test is right to fail. Clients get an extra refetch-everything frame
after an ordinary in-process write. That frame is noise, and the same race
can hit any SSE "single event" assertion.

## Root cause

**Reproduced** (2026-11-14). The loop: 8 parallel workers ran the test alone for 8 min under 4 `yes` CPU hogs, using the debug test binary. **2 of 664 runs failed (0.3 %)**, both with the same frame:

```
Frame { id: Some(4), event: Some("gap"), data: {"reason":"external commit with no attributable ticket, child, theme, or link delta","type":"gap"} }
```

That frame is the watcher's TCK-0073 unattributed-change gap. It is not a duplicate `link`.

The watcher can tick while another writer is in the middle of a mutation.
A mirror-regenerating mutation is not one SQLite commit. It is a
sequence of commits made while the writer holds the mirror lock:

1. The domain write commits: `store.link_add`, `task/mod.rs:1293`.
2. The in-process events are emitted: `task/mod.rs:1298-1305`.
3. Each endpoint's mirror files are regenerated: `task/mod.rs:1316-1317`.
   Each `write_mirror_file` makes several separate autocommits after the
   file lands: `mirror_record`, `mirror_history_record`,
   `mirror_parent_record` and `mirror_lines_record`
   (`mirror/mod.rs:2172-2205`). With two tickets that is about eight
   commits after the edge row.

The watcher (`server/events.rs:825-859`) runs every 250 ms
(`WATCH_TICK`, `events.rs:155`). It compares `PRAGMA data_version` with
the last value it saw. Suppose a tick lands between commit 1 and the last
bookkeeping commit:

- **Tick N** sees the edge. The link candidates are deduped against the
  ring, because the in-process twins already landed. So far this is
  correct.
- **Tick N+1** sees `data_version` move again, because of the trailing
  `mirror_*` commits. `reconcile()` finds no nameable delta and returns
  `false` (`events.rs:928-936`). `watch_mirror` did not run, because the
  temp files live in the ticket dir and the task-dir mtime does not
  change (`mirror/mod.rs:2236`). So line 856 emits
  `Change::unattributed_external_change()`, a `gap` frame
  ("external commit with no attributable … delta", `events.rs:167`).

Mirror-only commits are announced on purpose (module doc,
`events.rs:47-58`, TCK-0073). That rule is right for a finished external
write. It is wrong for the tail of a write the previous tick already
attributed. Normally the window is a few milliseconds out of 250, which
is about a 1–2 % chance per write. Under full-suite load, fsync and CPU
contention widen it, which explains why it shows up only in big runs.

A second race lives in the same window and has the same fix. The
dedupe grace is fixed at 25 ms (`EMIT_GRACE`, `events.rs:161`). If a tick
scans after commit 1 and the in-process `emit` (which needs the hub lock
and a `BEGIN IMMEDIATE` on `counters`, `events.rs:2038`) is delayed past
the grace, the watcher emits its own synthetic `link` twin
(`events.rs:937-955`). The client then gets three `link` frames.

Ruled out: the plan fingerprint (TCK-mawc/TCK-0138,
`events.rs:1670-1705`). It hashes only the three plan tables, which a
link never touches. The TCK-7mwg mirror probe also never fires here: HEAD
does not move and the task-dir mtime does not change.

## Proposed change

The watcher must never observe a mutation half-done. Every
mirror-regenerating write already holds the cross-process mirror lock for
its whole batch (`mirror/lock.rs` module doc). That covers in-process API
cores and external CLI processes alike. So the watcher reads only while
the lock is free.

- In `EventHub::poll_external_changes` (`events.rs:825`), after
  `watch_mirror()`, try to take the mirror lock with
  `mirror::lock::with_wait_limit(Duration::ZERO, || lock::acquire_root(root))`.
  - **Busy:** return without reading `data_version` and without moving
    `inner.data_version`. The commit stays pending, and the next free
    tick sees the whole mutation as one delta.
  - **Acquired:** hold the guard across the `data_version` read and
    `scan_locked`, then drop it before the `EMIT_GRACE` sleep. This needs
    `reconcile` to split, or to take the guard. Writers wait up to
    `SERVER_LOCK_WAIT` (10 s), and the CLI waits indefinitely, so a scan
    of a few milliseconds is harmless.
  - The lock is reentrant per thread (thread-local depth, `lock.rs:68`),
    and the watcher runs on its own `spawn_blocking` task, so it
    genuinely contends with request threads and other processes.
- **Starvation cap:** if the lock was busy for `WATCH_MAX_DEFER`
  consecutive ticks (proposed 8, which is 2 s, as a `const` next to
  `WATCH_TICK`), reconcile anyway with today's behaviour. A long
  `ticket sync` or a write loop must not freeze the feed. A spurious gap
  is only an extra refetch.
- `reconcile_now` (the reconnect sweep) takes the same try-lock. If the
  lock is busy, it skips the sweep, and the next tick covers it.
- Keep `EMIT_GRACE` as a safety net for writers outside the lock, such as
  DB-only single-transaction plan and claim writes.
- Update the module doc's "Unattributable commits" and "Dedupe"
  paragraphs (`events.rs:47-62`): the watcher reconciles only between
  mirror batches.

## Contract impact

None. No CLI, markdown, golden, `MD_FMT_VERSION` or schema change. SPEC
§7 already describes the watcher at the level of "reaches open browsers
within a tick". A sentence in §7's SSE paragraph ("the watcher reconciles
between mirror batches, deferring at most ~2 s") is optional and would
need a CHANGELOG line. §10 is unchanged: the watcher is one more
try-acquirer, like the mirror probe.

## Test plan

- **Deterministic unit test** in `server/events.rs` tests, beside
  `same_window_round_trip_announces_the_unattributed_gap`:
  1. Hold the mirror lock on a second thread.
  2. Commit a link row through a separate connection, then a
     `mirror_state`-only row.
  3. Call `poll_external_changes` twice and assert nothing is emitted.
  4. Release the lock, tick once, and assert exactly one `link` per
     endpoint and no `gap`.

  Then check the old behaviour as a control: without the lock, a tick
  between the two commits followed by another tick yields the
  unattributed gap.
- **Cap test:** hold the lock for more than `WATCH_MAX_DEFER` ticks and
  assert the delta still announces.
- The existing TCK-0073 round-trip gap test stays green (a finished
  external round trip still gaps).
- **Soak:** run the target test in a loop under CPU load, 8 parallel
  workers for about 8 min (the harness used in this investigation).
  The baseline is 2 failures in 664 runs. The fix must reach 0 failures
  in at least 1,000 runs; record the count.
- Full `cargo test` and `cargo test --features embeddings`, all `sse::`
  tests green. `scripts/e2e-loop.sh` green, since watcher timing touches
  sync and mirror behaviour.

## Done criteria

- The watcher never reads `data_version` while another writer holds the
  mirror lock (up to the cap). The unit tests above pin it.
- The soak loop shows 0 failures.
- The `just check`, embeddings and e2e-loop gates are green.
- The `events.rs` module doc is updated, plus a CHANGELOG line, and the
  SPEC §7 sentence if it is added.
