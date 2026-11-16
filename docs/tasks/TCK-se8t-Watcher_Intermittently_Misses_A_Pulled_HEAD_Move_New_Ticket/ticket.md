---
id: TCK-se8t

title: Watcher intermittently misses a pulled HEAD move + new ticket dir under load

status: done
closed: 2026-11-16T00:18:25Z
status_changed: 2026-11-16T00:18:25Z

theme: mirror-sync

release:

created: 2026-11-15T20:52:21Z

blocks: []

related: [TCK-96sw]

parent:

rank:
---

# Description

## Problem (verified 2026-11-16)

`server::sse::git::a_pulled_head_move_and_new_directory_announce_a_task_event` (`crates/ticket/tests/server/sse/git.rs:35`, formerly `tests/api/sse/git.rs`) sometimes gets no `task` frame within `EXPECT` (10 s). It fails only under load (the TCK-96sw measurements). The test writes in this order: `mkdir` of the new ticket dir (bumps the task-dir mtime), `ticket.md`, `history.log`, then `fabricate_head` (`HEAD`, then the ref, both via `std::fs::write`, which truncates and then writes).

**Primary hypothesis (H1): the watcher records a probe it never acted on.** In `EventHub::watch_mirror` (`src/server/events.rs:955`):
1. `now = probe()` (`:964`) is compared with `last`.
2. `watch_tick` runs the pre-flight (`:974`, `src/mirror/checkout.rs:438`), which reads the fingerprint and the task-dir mtime itself (`checkout.rs:300-301`).
3. Then `last = probe()` is taken **again** (`events.rs:986-990`).

Anything that lands between the pre-flight's reads and that re-probe goes into `last` without the pre-flight having seen it. Every later tick sees `probe == last` and returns at `:970`, so the watcher stops until something else changes.

How this fails the test:
- A tick lands after the `mkdir` but before `ticket.md` exists. The pre-flight takes the HEAD-unmoved branch (`checkout.rs:372-394`). `new_ticket_dirs` skips the directory (no `ticket.md`, `:611`), and `task_dir.mtime_ns` is recorded.
- The ref write lands while that tick is still committing. The re-probe stores `(SHA_B, M1)`.
- The database still has `git.checked = SHA_A`, but the watcher never runs the pre-flight again. Writing `ticket.md` does not move the task-dir mtime, so nothing re-triggers. Nothing is adopted and no `task` frame is sent.

This fits every observation:
- The window is the length of one pre-flight (meta reads, a `readdir`, a WAL commit), so it widens under IO load.
- The draft's deliberate 700 ms pauses put whole ticks inside the gaps instead of overlapping a write, which is why all five probes passed.
- It predates TCK-96sw.

Real users hit it too: a `git pull` while `ticket serve` runs gives a stale board until the next unrelated change.

**Secondary hypotheses**, to confirm or rule out during the investigation:
- **H2: a truncated ref read** (an artifact of the test). `std::fs::write` truncates first. `fingerprint` (`src/project/git_state.rs:53`) reads an empty ref as `main@unborn`, so `MoveClass::between(A, unborn)` can record a spurious **pause** plus a `sync` frame. The next tick recovers (`checked != now`, the pause re-checks), but under load that can push the frame past 10 s. Real git renames a lock file, so the ref is never seen truncated.
- **H3: a half-written `ticket.md`.** `is_file()` is true as soon as the file is created. Adopting a 0-byte or partial file becomes an adoption conflict and a `sync` frame instead of `created`. Check whether a conflicted adoption is retried by the next HEAD-move pass.
- **Ruled out by reading the code:**
  - The busy paths (the project mutex `try_lock` `WouldBlock`, `:961`, and mirror-lock contention, `:976-981`) return without touching `last` and retry on the next tick.
  - `WATCH_MAX_DEFER` (`:174`) only gates the `data_version` reconcile. The watcher's own `watch_tick` lock is released before that reconcile, and each parallel suite copy has its own root and lock.
  - Dedupe (`ring_covers_change`) has no twin for a brand-new id.

## Scope

**In:** confirm H1 (and H2/H3) under load, fix the watcher, add a deterministic regression test, and make the test's ref write atomic.
**Out:** the CLI pre-flight. It already records only values it read **before** looking (`mtime_now` is read before `new_ticket_dirs`), so it errs toward re-checking. Also out: the general "directory created before its `ticket.md`, no HEAD move" adoption gap (a hand copy without git). If H3 shows it matters, file it separately.

## Design

1. **Reproduce first.** No stress harness was ever committed (TCK-96sw's was ad hoc). Use: `cargo build --tests`, then 4 parallel loops of `cargo test --test server sse::git:: -q`, with `yes > /dev/null` ×N plus a `dd`-to-tempfile IO hog, for 400 runs. Log the probe tuples (`tracing::debug!` in `watch_mirror`, server spawned with `RUST_LOG=ticket=debug`, stderr kept on failure) to confirm the H1 sequence on a failure. Record the numbers on the ticket.
2. **Fix H1.** Change `preflight_gated` / `watch_tick` to return the probe they **acted on**: the `(fp_now, mtime_now)` read at `checkout.rs:300-301`, e.g. `watch_tick(..) -> Result<(RegenReport, Probe), _>`. `watch_mirror` stores that probe in `last` instead of re-probing. A change that lands mid-tick then always differs from `last`, and the next tick runs the (idempotent) pre-flight again. On the `Unadopted` early return, return the probe without touching `last`.
3. **Regression test** (in-crate, `server/events.rs` `mod tests`). Build a hub with a `MirrorWatch` over a struct-literal `ResolvedProject` (the pattern at `events.rs:2599`) and a fabricated `.git`. Add a `#[cfg(test)]` thread-local hook that runs between `watch_tick` and the `last` update. The hook moves the ref and writes the `ticket.md`. Assert that the **second** `poll_external_changes` adopts the ticket and emits a `task`/`created`. Without the fix, this fails every time.
4. **Test hygiene (H2).** In `tests/server/sse/git.rs:8`, `fabricate_head` writes a temp file and renames it over the ref, the way git does.

## Contract impact

None: no wire, CLI, golden or SPEC change. The SPEC §7 watcher wording ("probes the mirror so a git pull does too") becomes true. Add a CHANGELOG line (user-visible fix).

## Acceptance criteria

- The new unit test fails on `main` and passes with the fix.
- The repro harness shows the failure rate before the fix and 400/400 after it, under the same load.
- `sse::git::` has no `std::fs::write` straight onto a ref.

## Gates

`just check`, `cargo test --features embeddings`, `scripts/e2e-loop.sh` (sync/mirror behavior), and `cargo test --release perf_ -- --ignored --test-threads=1` (the HEAD-move check is a perf budget; the change has to stay allocation-neutral).

## Risks / open points

- If the harness never reproduces the failure even before the fix, ship the fix anyway on the strength of the deterministic test, and keep H2/H3 notes on the ticket.
- TCK-5cra changes how `preflight_gated` writes its `mirror_meta` bookkeeping (deferred until a successful write). Whichever lands second rebases. The watcher path must still commit its bookkeeping right away.


## Findings (2026-11-16)

Harness: debug `server` test binary run directly, `sse::git::` filter, 4 parallel workers × 100 runs, `yes > /dev/null` × ncpu (12) plus a looping 256 MB `dd conv=fsync` IO hog.

- **Before the fix:** 399/400 (1 failure), and 397/400 (3 failures) on a second run with diagnostics. Every failure was `a_pulled_head_move_and_new_directory_announce_a_task_event` with `seen = []`.
- **H1 confirmed.** A temporary per-tick log compared the probe the pre-flight acted on with the watcher's re-probe. 26 of the 800 server roots had a tick where the pre-flight acted on `main@1111…` while the re-probe stored `main@2222…`. In each case that was the root's last pre-flight. When `ticket.md` already existed at that tick, the HEAD-unmoved branch adopted it anyway and the test passed, but HEAD's move was never checked. When it did not exist yet, the test failed.
- **H2 seen.** One root (the paused-switch test) read `refs/heads/feature@unborn`. That is the non-atomic `fabricate_head`, which writes HEAD before the ref. The fix: write the ref first, then HEAD, each through `.lock` + rename.
- **H3: harmless here.** A parse conflict on a half-written `ticket.md` is not persisted (`adopt_dir` returns a `Conflict` record and writes no `mirror_state`), so the next pass that lists dirs retries it. In this test the HEAD move always lands after `ticket.md` is complete. The general "no HEAD move, `ticket.md` finished later" gap stays out of scope, as the spec says.
- **After the fix:** 400/400 under the same load.
