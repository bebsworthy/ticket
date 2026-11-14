## Goal

With the TCK-5j2x redirect, every agent worktree writes the main checkout's mirror and runs `git mv` (title renames, `mirror/mod.rs::rename_dir`) against the main checkout's index concurrently. Concurrent `git mv` fails on `index.lock`, and `rename_dir` then silently degrades to a plain rename that git records as delete+add.

Mirror batches from two processes can also interleave. Process B writes a file between its DB commit and its `mirror_state` upsert, and process A's pre-mutation `import_pass` classifies that file as drifted with a stale recorded revision. A then reports a spurious "both sides changed" conflict and exits 2.

The fix: serialize mirror work across processes with one advisory lock, and drop `git mv` for directory renames so agents never touch the main checkout's index. Re-evaluating the redirect is analysis only (see the last section; follow-up TCK-23gt).

## Design

**Lock file.** `<root>/.ticket/ticket.db-mirror.lock`, where `root` is `resolved.root`. With the redirect that is the main checkout, so every agent worktree shares one lock. Under `TICKET_WORKTREE=local` each worktree has its own `.ticket/` and its own git index, so there is nothing to share. The name sits beside `ticket.db-wal`/`-shm`, so an existing ignore rule for the DB's sidecars (this repo's `/.ticket/*.db*`) covers it. A bare `.ticket/mirror.lock` would show up as an untracked file in every repo. The file is never deleted: unlinking a flock file races a waiter onto a dead inode.

**Primitive.** `fs2::FileExt` (already a dependency; the precedent is `project/registry.rs::save`) gives `flock` on macOS and Linux and `LockFileEx` on Windows. It is advisory and exclusive. **The kernel releases it on process death, SIGKILL included, so there is never a stale lock to clean up.** The file's contents are informational only. After acquiring, the holder truncates the file and writes `pid <n>\ncommand <ticket subcommand>\nsince <utc>\n`, which a timed-out waiter quotes.

`try_lock_exclusive` errors are handled as follows:
- **WouldBlock:** the lock is contended. Retry on a backoff (10 ms doubling to 200 ms per sleep) **with no timeout** (decided), printing `waiting for mirror lock held by pid N (<command>, since <utc>)` to stderr every `MIRROR_LOCK_NOTICE = 5 s` (a const in `consts.rs`; tests shorten it through a test-only env hook, as with `TICKET_SSE_HEARTBEAT_MS`).
- **Any other error** (ENOLCK/ENOTSUP on some network filesystems): proceed **unlocked**, with one stderr `warning:` per process. An advisory lock must never brick the tool.

A CLI waiter never fails on the lock: Ctrl-C (or killing it) is the way out, and nothing has been written while it waits (see the ordering rule).

**Scope and reentrancy.** `mirror/lock.rs` (new) provides `acquire(resolved) -> Result<MirrorLock, TicketError>`, a RAII guard. A thread-local depth map keyed by lock path makes it reentrant on one thread: a nested acquire only increments the depth, and the flock is dropped at depth 0. This matters because flock is per open-file-description, so a second `open` + `flock` in the same process would deadlock against itself. The guard is `!Send`.

Two layers take the lock:
1. **Whole mutation cores**, so the window from import, through the DB write, through regeneration is atomic for other processes (this removes the spurious-conflict race): `task::{new_with_parent, update_with, move_positioned_with, content_with, delete_with, restore_with, link_with}`, `task/order.rs` (set/move), `assets.rs` (add/edit/remove), `questions.rs` (paths that call `regenerate_questions`), and `sync::sync_full` (the whole run, flags and picker included).
   - `edit_with` takes it around `import_pass` and again around the post-edit regeneration, and **releases it while `$EDITOR` runs**: an interactive session must not block agents for minutes.
   - The TTY picker in `sync_full` waits on a human too, so it releases around each prompt and reacquires before applying.
2. **Every mirror write entry point**, defensively, so a caller added later cannot skip it: `import_pass`, `regenerate_ticket`, `regenerate_file_forced`, `regenerate_questions`, `repair_missing_files`, `purge_ticket`, `board::board_pass`, and every git subprocess.

Read paths (show, list, search, `GET /api/sync` audit, `sync` audit-only) take nothing, so the perf budgets are untouched.

**Ordering rule.** The mirror lock is always taken before any SQLite write transaction, never inside one; `debug_assert!(store.is_autocommit())` at acquire enforces it. The reverse order (holding a SQLite write lock while waiting on the mirror lock) is the only deadlock shape. The busy_timeout would turn it into a failure, not a hang, but the assert keeps it out entirely.

**Git subprocess helper.** `mirror::git::run(resolved, args) -> GitOutcome` is the one way to spawn git. It runs under the lock with `current_dir(root)`, `stdin(null)` and `LC_ALL=C` (so stderr is matchable), and treats a failure as **index contention** when stderr names `index.lock` or `<gitdir>/index.lock` exists. The gitdir comes from 0134's `worktree::git_dirs`, or `<root>/.git` before 0134.

Contention is retried with a backoff of 25 ms doubling to 400 ms, for up to `GIT_INDEX_LOCK_WAIT = 5 s`, which covers a user's own `git commit`/`status` in the checkout (our flock cannot see those). After that the command fails with a Conflict naming `<gitdir>/index.lock`; a leftover `index.lock` is never deleted (git's own guidance). **`rename_dir` no longer spawns git** (decided): every directory rename is a plain atomic `rename`, and git's similarity-based rename detection records it at `git add -A`/commit time. The helper's only callers are TCK-17w7's per-repo migration commit and TCK-9rzk's `git config` registration.

**The server.** API cores already serialize in-process on `Arc<Mutex<ResolvedProject>>` (`server/api.rs::run_core`); the flock adds the cross-process half. API handlers do **not** wait indefinitely: a request parked on the flock would hold the project mutex and freeze every other request. They retry with the same backoff for up to `SERVER_LOCK_WAIT = 10 s`, then answer 409 `ok:false` code `conflict` naming the holder (the SPA shows a retryable toast). 0134's watcher pass uses a single try-acquire per tick (on contention it retries on the next tick).

## Files & functions to change (verified)
- `consts.rs`: `MIRROR_LOCK_FILE`, `MIRROR_LOCK_NOTICE`, `SERVER_LOCK_WAIT`, `GIT_INDEX_LOCK_WAIT`.
- New `mirror/lock.rs` (guard, depth map, holder info, test hooks) and new `mirror/git.rs` (`run`, contention detection).
- `mirror/mod.rs`: `rename_dir` becomes a plain rename (drop the `git mv` call and its fallback warning). The listed entry points acquire the lock.
- `mirror/board.rs::board_pass`.
- `store/mod.rs`: `pub fn is_autocommit(&self)`, wrapping rusqlite `Connection::is_autocommit`.
- The cores listed above in `task/mod.rs`, `task/order.rs`, `assets.rs`, `questions.rs`, `sync/mod.rs` and `sync/resolve.rs` (picker release).
- No dependency change.

## Contract changes
- SPEC §5.1 (the lock file in the `.ticket/` layout), §5.2 rename bullet (plain rename, no `git mv`), §5.3 worktree bullet (writes from worktrees are serialized), §10 (replace "all writers coordinate through the DB" with the lock rule: holder info, the indefinite CLI wait with a 5 s notice, the server's 10 s bounded wait and 409).
- One CHANGELOG line in the same commit. ARCHITECTURE §5 "Concurrency"; CONVENTIONS gotchas: never unlink the lock file; take it before any transaction; never hold it across a human prompt.
- No CLI, help or markdown change, so no golden or `MD_FMT_VERSION` move. No schema change. New error and warning strings only.

## Test plan
- **Unit tests (`mirror/lock.rs`):** nested acquire on one thread does not deadlock and releases at depth 0; thread A holds while thread B waits and emits the notice naming A's pid, then acquires after A releases; an injected unsupported-lock error proceeds with the warning.
- **`tests/mirror_lock.rs` (new, spawned binary, hermetic `World` as in `kill_points.rs`).** Test-only hooks `TICKET_TEST_HOLD_MIRROR_LOCK_MS` (sleep while holding, inside `update_with` after its import) and `TICKET_TEST_MIRROR_LOCK_NOTICE_MS`. Cases:
  - (a) B waits behind A, and both exit 0.
  - (b) B prints the waiting notice naming A's pid (notice interval shortened by the hook) and completes after A, exit 0. Server variant: an API PATCH behind a held lock answers 409 `ok:false` after the (shortened) bounded wait.
  - (c) A is SIGKILLed while holding; B acquires within 1 s.
  - (d) The interleave race: 8 processes updating one ticket concurrently all exit 0 with no `mirror conflict` warning, and `ticket sync` exits 0. Without the lock this flakes; that is the regression proof.
- **`tests/mirror_cli.rs` (skipped without git):**
  - (e) A pre-created `.git/index.lock` plus a title change: the directory is renamed with no git call and no warning, and the index is untouched.
  - (f) After a title change, `git add -A && git commit` records a rename (`git show --name-status` shows `R`).
  - (g) 8 concurrent title renames of distinct tickets all exit 0, none touches the index, and `ticket sync` exits 0.
  - (h) The same across two linked worktrees via the redirect (the `worktree_cli.rs` helper).
  - The existing `git_failure_falls_back_to_a_plain_rename_with_a_warning` test is removed (no git call remains in renames).
- **Other gates:** the perf leg is unchanged (reads lock nothing); `kill_points.rs` gains a check that the lock is free after every SIGKILL row; `just check`, the embeddings leg and `scripts/e2e-loop.sh` stay green.

## Step order
1. `consts` plus `mirror/lock.rs` with unit tests.
2. `mirror/git.rs` (index.lock retry); `rename_dir` as a plain rename, with tests (e)–(f).
3. Entry-point guards.
4. Core-level guards, with the `edit_with` and picker release points.
5. `is_autocommit` assert.
6. `tests/mirror_lock.rs` and the stress tests (g)–(h).
7. SPEC, CHANGELOG, ARCHITECTURE and CONVENTIONS.

Land this before 0134's watcher step and 0128's migration commit, because both depend on the helper and the lock.

## Risks
- A long `sync` (a 10k adoption) makes concurrent agents wait; they print the holder every 5 s and proceed when it ends. API requests get a 409 after 10 s instead.
- An unlocked fallback on exotic filesystems reopens the race there; the warning makes that visible.
- Holder info is best effort: there is a brief window after acquire before the rewrite.
- A missed core shows up only as narrower locking, because the entry-point guards still serialize file batches.

## Analysis: write the mirror into the worktree's own tree? (recommendation, not implemented)
- **A, status quo (redirect, mirror in the main checkout):** one live DB, so the agent↔human question loop works instantly across worktrees. The costs: agents' ticket changes pile up uncommitted in the main checkout, and agents stage renames into the human's index. With this ticket, those writes are at least serialized.
- **B, shared DB with each worktree writing its own mirror:**
  - `mirror_state` is keyed by root-relative path (one row per file), so several trees overwrite each other's hashes. It would need tree-qualified rows (a schema change) and per-tree 0134 fingerprints.
  - Every regeneration would also project *other* agents' DB changes into this agent's branch. Deterministic renders merge cleanly when identical, but the branches carry unrelated ticket churn.
  - Rejected.
- **C, per-worktree DB (`TICKET_WORKTREE=local` as default), files as truth:** this matches 0127's principle. A worktree becomes a clone, and ticket changes ride the branch and merge back, which 0134 imports as an `advance`. It needs 0128–0133 plus 0131 (comments/questions in files). It also breaks the live agent↔human loop, since a question an agent asks reaches the human only at merge.
- **Recommendation:** keep A as the default. Evaluating C after the layout tickets land is filed as TCK-23gt (behind the existing env, no config knob).

  **R1, a cheap win** (superseded: the decision below drops `git mv` for every rename): when resolution came through a worktree (`resolved.via_worktree.is_some()`), use a plain rename instead of `git mv`. Agents would then never touch the main checkout's index: no `index.lock` contention and no surprise staged renames. Git's similarity-based rename detection still pairs the paths at `git add -A`/commit time, because only the title line changes. This is a SPEC §5.3 behavior change, so it is listed as a question, not built here.

## Resolved questions (2026-11-13)

Decided by the owner; where the text above says otherwise, these win.

- **`git mv`:** dropped for every directory rename, not only worktree-originated ones: renames are plain atomic renames and git's rename detection records them at commit time. This removes the shared-index contention at its root; the `index.lock` retry remains only for the TCK-17w7 migration commit and TCK-9rzk `git config` registration. SPEC §5.2/§5.3 change accordingly.
- **Lock wait:** wait indefinitely (no `MIRROR_LOCK_WAIT` timeout), printing `waiting for mirror lock held by pid N (<command>, since <utc>)` to stderr every 5 s. The watcher keeps its single try-acquire per tick.
