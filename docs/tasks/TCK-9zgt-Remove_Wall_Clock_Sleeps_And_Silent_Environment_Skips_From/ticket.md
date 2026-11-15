---
id: TCK-9zgt

title: Remove wall-clock sleeps and silent environment skips from the Rust suites

status: done
closed: 2026-11-15T18:07:18Z
status_changed: 2026-11-15T18:07:18Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: [TCK-ztck]

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified 2026-11-15)

**Sleeps.** Counts are call sites. Measured debug wall time per binary is in brackets; cargo runs test binaries one after another, so these add up.

| File | Sleep | Calls | Why | Wall |
|---|---|---|---|---|
| `checkout.rs:56` `settle()` | 3 s | 10 | mtime must exceed `generated_at + MOVE_MTIME_SLACK_SECS` (2 s, `src/mirror/checkout.rs:552`) | 6.8 s |
| `merge_driver.rs:54` `settle()` (draft said `:24`) | 3 s | 19 | same | 9.9 s |
| `history_log.rs:243` `next_second()` | 2.1 s | 7 | distinct second-precision `modified_at`/`at` stamps across two clones | 7.0 s |
| `discussion_sync.rs:296` `next_second()` | 2.1 s | 2 | same | 5.1 s |
| `board_rank.rs:231`, `mirror_layout.rs:246` | 1.1 s | 1 each | `modified_at` must move | 1.3 / 1.2 s |
| `scripts/e2e-loop.sh:311,315,346` | 3 s | 3 | the mtime slack again | ≈9 s |

The total is ≈31 s of the default suite's wall time. The draft's "~150 s" counted thread-time, and its "2.1 s × 11" is really 7 + 2 calls.

There is already a precedent for the fix: `sse.rs:2509` and `kill_points.rs:724` move the mtime forward with `File::set_modified`, and CONVENTIONS.md:161-164 already says "Fabricated-HEAD tests set the mtime forward instead". `clock.rs` has no override: `now_utc()` is `Utc::now()`, with 54 call sites.

**Silent skips.** `require_git!` / `git_available()` is copied into `checkout.rs:45`, `merge_driver.rs:44`, `init_gitignore.rs`, `mirror_cli.rs`, `worktree_cli.rs` and `claim.rs`. `claim.rs:553` returns **with no message at all**, and `claim.rs:176` skips a branch without saying so. The draft missed `seed_history.rs:65` (git + python3). In `e2e-loop.sh:357` the git leg prints "skipped" and the run still ends green. That script is not run in CI, so the CI risk applies to the Rust tests only.

**Vague constraint asserts.** `store.rs:236-315` asserts `is_err()` on raw inserts without checking which constraint failed. Positive controls exist (`:273-291`) and limit the risk, but an unrelated failure, such as a typo in a column name, would still pass.

## Scope

**In:** every sleep above; the skip macros; the store constraint table.
**Out:** sub-second polling loops (`serve.rs`, `sse.rs:664`, `mirror_lock.rs:127`, `embed.rs:318`) and SSE timing, which belong to TCK-96sw. `serve.rs:551` (3.5 s) is a deliberate shutdown-budget probe and stays, with a comment.

## Design

1. **mtime slack:** add `common::mtime::forward(root: &Path)`, which sets `mtime = now + 30 s` on every file under the task dir via `std::fs::File::set_modified` (std, no new dependency). Call it right after each git operation that rewrites mirror files (checkout, merge, pull, reset), and delete `settle()`.
   - This is safe because the mtime only selects *candidates*: a forwarded file whose bytes are unchanged is skipped before `check.files` is counted (`src/mirror/checkout.rs:510-512`), so counts don't change either.
   - If `forward` turns out to be wrong for a scenario, use an `#[ignore]`d slow variant instead of putting the sleep back.
2. **Same-second stamps:** add a thread-local test clock.
   - In `src/clock.rs`: `thread_local!(static OFFSET: Cell<i64>)`. `now_utc()` returns `Utc::now() + OFFSET`.
   - `#[doc(hidden)] pub fn advance_for_tests(secs: i64)` adds to the offset.
   - It is thread-local because each `#[test]` runs on its own thread and the two-clone tests are in-process. It costs one TLS read per write and is invisible to the binary.
   - `next_second()` becomes `ticket::clock::advance_for_tests(2)`.
   - Audit that every timestamp in these flows goes through `now_utc()`. Today `Utc::now` appears only in `clock.rs`; `task/mod.rs:715` uses `SystemTime` for id nanos, which is fine.
   - board_rank / mirror_layout: first just delete the sleep. `monotonic_after` already guarantees `last + 1 s`, so it may be redundant. Fall back to `advance_for_tests(2)` if the assertion fails.
3. **e2e-loop.sh:** after `G checkout -q old`, `G checkout -q -` and `G merge`, run `find docs/tasks -type f -exec touch -t 209901010000 {} +`. This is POSIX `touch -t`, portable to macOS and Linux. Delete the three `sleep 3`. In the git-missing branch: `[ -n "${CI:-}" ] && die "git leg needs git in CI"`.
4. **Skips:** add one `require_tool!(name)` macro (git, python3) in `tests/common/mod.rs`. With `CI` set it `panic!`s; otherwise it prints `skipping: … needs {name}` and returns. Replace all seven local copies, and give `claim.rs:176/553` a message. Coordinate with TCK-46ek's `common/cli.rs` (no overlap: different file).
5. **store.rs constraints:** make the checks table-driven as `(label, sql, Expect::{ForeignKey, Check, Ok})`. Assert on `rusqlite::Error::SqliteFailure(e, _)` with `e.extended_code == SQLITE_CONSTRAINT_FOREIGNKEY / _CHECK`. The raw SQL stays, because this tests the schema itself (documented exception to "all SQL in store/").
6. **Docs:** in CONVENTIONS.md, replace the ":115-116" and ":161-164" bullets with the forward/advance helpers.

## Contract impact

None on the CLI, goldens or SPEC. `clock.rs` gains a hidden public fn (library surface only). Update CONVENTIONS.md. CI yaml and justfile are unchanged.

## Acceptance criteria

- `grep -rn "sleep(" crates/ticket/tests` lists only sub-second polls, plus `serve.rs:511-633`, each with a justification comment. No sleep is ≥ 1 s except `serve.rs:551`.
- `grep -n "sleep 3" scripts/e2e-loop.sh` finds nothing, and `scripts/e2e-loop.sh` is green.
- Combined wall time of checkout, merge_driver, history_log, discussion_sync, board_rank and mirror_layout goes from ≈31 s to < 8 s (debug). Record before and after.
- With `CI=1` and git hidden from `PATH`, `cargo test --test checkout` fails loudly instead of passing.
- Every store constraint row asserts its constraint code.

## Gates

`just check`, `cargo test --features embeddings`, `scripts/e2e-loop.sh` (this touches the sync/mirror test behaviour). Perf leg not needed.

## Risks / open points

- **Question filed:** test-clock form. The default is the thread-local hidden fn above; the alternative is a debug-only `TICKET_TEST_NOW` env var.
- Forwarding mtimes on *every* task file makes more files candidates. That is correct but could hide a regression in candidate selection. Keep `checkout.rs` scenario (f), "reads stay silent", and add one test that forwards nothing and asserts the untouched file is not read, if that is observable.
