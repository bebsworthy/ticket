## Goal

Git changes the mirror under the DB in four ways today, and none of them is handled. A checkout or `git stash`/`reset --hard` puts back bytes that look like hand edits, and the guard auto-imports them over newer DB state: `db_side_is_clean` in `mirror/import.rs` passes because the recorded `ticket_revision` still matches. A pull's edits and new directories stay invisible until `ticket sync`, because `import_pass` only looks at the mutated ticket and adoption runs only in `run_imports_and_adoptions`. And the SSE watcher polls only `PRAGMA data_version`. This ticket handles all four without config knobs, git hooks or git subprocesses.

## Design

**1. Regressed files (the stale guard).** "Stale" already has a meaning in sync (a clean file whose recorded revision lags the DB, kill-point row 1), so this verdict is called **regressed**. A present, drifted `ticket.md`/`spec.md` (and, once 0130/0131 land, `history.log`/`discussion.jsonl`) is regressed when either rule holds:
- **R1, an earlier generation of ours:** its hash is in `mirror_history` for `(ticket, file name)` and is not the hash of any of the ticket's current `mirror_state` rows. A checkout, stash or reset that restores our own older output is caught exactly. This needs no timestamps, so it survives 0129 dropping `modified:`/`revision:`. With volatile lines gone, identical DB states render identical bytes, so the check works.
- **R2, a history regression:** the file's status history (from 0130's `history.log`, or the `history:` frontmatter before 0130) is a strict subset of the DB's `status_history`: some DB entry is missing and nothing is new. If entries are both missing and new, that is a **conflict** ("history diverged from the database"); a union-merged log can only lose entries through a checkout. If the file only adds entries, it is news, and 0130's import rules apply.

A regressed file is never auto-imported and never overwritten. It becomes a `ConflictRecord` whose reason starts `regressed:` and names the generation time (R1) or the missing entries (R2). It goes through the existing channels: mutation warning plus exit 2, sync listing, TTY picker. **The deliberate-rollback flag is the existing `ticket sync --keep-file <path>`** (`<ID>:*` for a whole ticket). `force_import_file` already skips `decide_drifted_file`, so a rollback is exactly "the file wins although the DB is newer". `--keep-db` restores the newer state (the file is archived first, as for any conflict). No new flag, so the frozen CLI tree is untouched.

**2. The recorded git state.** `project/git_state.rs` (new, files only) computes an opaque **fingerprint** for the project root's repository:
- Walk up from `resolved.root` to the first `.git`. A directory gives gitdir = commondir. A file gives gitdir via its `gitdir:` line and commondir from `<gitdir>/commondir`, using the parsing that `worktree.rs` already has.
- Read `<gitdir>/HEAD`. A `ref: <name>` resolves from the loose `<commondir>/<name>`, then from the matching `<commondir>/packed-refs` line (re-read only when the packed-refs mtime changes). An unresolvable ref is `unborn`; otherwise HEAD holds a detached sha. With a `<commondir>/reftable/` directory, the sha becomes `reftable:<hash of tables.list>`. That over-triggers, which is harmless.
- `ORIG_HEAD` is the trimmed content of `<gitdir>/ORIG_HEAD`, or `none`.
- The fingerprint is `{ref-or-"detached"}@{sha} orig={orig}`. Any read failure means `None` (no git logic, never an error), the same rule as `worktree.rs`.

In redirect mode the root is the main checkout's, so its HEAD is the one tracked. That is correct, because the mirror lives there.

**3. Movement classes and the pause** (`mirror/checkout.rs::preflight`). `mirror_meta` stores the keys `git.reconciled` (the fingerprint when the mirror was last judged consistent), `git.checked`, `git.pause` (JSON `{from,to,class,drifted,regressed,new_dirs,at}`) and `task_dir.mtime_ns`. When `fp_now` differs from `git.checked`, preflight classifies the change against `git.reconciled`:
- **switch:** the HEAD ref name changed, or HEAD was detached or re-attached, or the detached sha moved (checkout, switch, bisect, a rebase in progress).
- **advance:** same ref name, new sha (pull, merge, commit, reset, finished rebase).
- **orig:** only `ORIG_HEAD` changed (`reset --hard` onto the same commit).

The **check pass** loads every `mirror_state` row in one read and stats each file. A file is a candidate when it is missing or its mtime is more than 2 s past `generated_at`; git always writes mtime = now. Only candidates are read and hashed. They are classified as clean, drifted-news or regressed. The new-directory scan (step 4) also runs.

**"Many" is defined as follows.** Auto-import is **paused** when any of these holds:
- the class is `switch` and anything drifted or appeared;
- at least one file is regressed (the move went backwards);
- drifted tickets plus new directories exceed `MOVE_AUTO_IMPORT_MAX = 25` (a const in `consts.rs`, not a knob). That bulk belongs to the explicit sync, and the cap bounds a mutation's latency.

Otherwise the pass imports every drifted ticket through `regenerate_ticket` (the guarded path, so R1/R2 still apply per file), adopts the new directories, and records `git.reconciled = git.checked = fp_now`. When paused, it stores `git.pause` and `git.checked = fp_now` but leaves `git.reconciled` alone.

While paused, `import_pass` skips the auto-import and adoption arms. The import arm inside `regenerate_ticket_impl` (guard = true) is gated too, because link ops do not move the revision and would otherwise import through `db_side_is_clean` after the op. A drifted file of the mutated ticket therefore becomes a conflict record (`paused: git HEAD moved …`), and one warning goes out on the mutation-conflict channel (exit 2): `` warning: git HEAD moved since the last `ticket sync` (<class>: <old7> → <new7>; N files changed, M regressed) — auto-import is paused; run `ticket sync` ``. Returning to the reconciled fingerprint (for example `git checkout -` back) re-runs the check, finds nothing drifted and clears the pause. The mutating `ticket sync` (not `GET /api/sync`) records `git.reconciled = git.checked = fp_now` and clears `git.pause` at its end, whatever conflicts remain: those are now explicit records. With no recorded fingerprint (an upgrade or a new DB), preflight records the current one without checking.

**4. Pre-mutation adoption.** If `task_dir.mtime_ns` changed (a directory was added, removed or renamed) or the check pass runs, `adopt_new_dirs` adopts. It is extracted from `run_imports_and_adoptions` and shared by sync and preflight, with the same shape rules, the `mirror_states_with_prefix` emptiness check and the deferred `finish_adoption` parents. It adopts unknown, adoption-shaped directories up to the same cap; past the cap it warns `run ticket sync`. TCK-0102 is unchanged: while the DB has no ticket row, preflight does nothing and the existing hint stands.

**5. Hooks.** `preflight` runs at the top of `mirror::import_pass`, which covers update, move, edit, content, delete, restore, link and assets. It is also called explicitly by `task::new_with_parent` and by `task/order.rs` before its `board_pass` (the two mutation cores that skip `import_pass`). Unmoved, it costs one `mirror_meta` read, HEAD plus ref reads and one stat. `project::resolution::resolve` (CLI reads) prints one stderr line when `fp_now != git.reconciled`. It says `note: … the next mutation or ticket sync imports the changes` when not paused, or the pause warning when paused. stdout, `--json` and exit codes stay unchanged, as with TCK-0102.

**6. SSE watcher.** In `server/events.rs`, `ensure_hub` also receives the project's `Arc<Mutex<ResolvedProject>>`, taken from `AppState::project` in `events_endpoint`. Each 250 ms tick in `poll_external_changes` first compares the fingerprint and `task_dir` mtime with the hub's last values. That costs about four syscalls and needs no new dependency (`notify` is not in Cargo.toml and is not needed). When they change, it runs `preflight` under the project mutex using try-lock semantics (if the lock is busy, the next tick retries). Imports bump `data_version`, and the existing reconcile announces them as `task` synthetics. A paused or conflicted outcome emits the existing `Change::sync(conflicts, missing, extra)`, so the SPA's `syncNotice` shows it with no wire change. Run under 0136's mirror lock.

## Files & functions to change (verified)
- `project/worktree.rs`: factor out `pub(crate) fn git_dirs(dir) -> Option<GitDirs{gitdir, commondir}>` on top of `parse_gitdir_line`/`absolute_against`/the commondir read. `detect_linked_worktree` uses it. New `project/git_state.rs`: `fingerprint(root)` and `MoveClass::between(old, new)`.
- `store/schema.rs` (appended migration; current `STORAGE_SCHEMA_VERSION = 11`, bumped by 0128 first, so use the next free number):
  - `mirror_meta(key TEXT PRIMARY KEY, value TEXT NOT NULL)`
  - `mirror_history(ticket TEXT NOT NULL, name TEXT NOT NULL, hash TEXT NOT NULL, generated_at TEXT NOT NULL, PRIMARY KEY(ticket,name,hash))`
  - No backfill.
  - `consts.rs`: the version, `MIRROR_HISTORY_KEEP = 32`, `MOVE_AUTO_IMPORT_MAX = 25`.
- `store/mirror_state.rs`: `mirror_meta_get/set/delete`, `mirror_history_record` (upsert, then keep the newest 32 per `(ticket,name)`), `mirror_history_prior(ticket, name)`, `mirror_history_delete_ticket`.
- `mirror/mod.rs`:
  - `write_mirror_file`: record history beside `mirror_parent_record` (same id derivation through `ticket_dir_id`), in one transaction with `mirror_record`.
  - `import_pass`: preflight plus the pause gate.
  - `purge_ticket`: delete the ticket's history.
- `mirror/import.rs`:
  - `decide_drifted_file` gains `prior: &[String]` and the R1/R2 rules, placed after parse and before `db_side_is_clean`. It stays store-free, so the read-only audit shares it.
  - `ConflictRecord.regressed: Option<Regressed>`, with additive `--json` `regressed: {rule, generated_at|missing}`.
  - `conflict_warning`: the regressed reason names both flags.
- `sync/mod.rs`:
  - `run_audit`/`audit_one_ticket` and `run_imports_and_adoptions` load priors only for files already Drifted (an indexed lookup), so a clean 10k audit pays nothing.
  - Extract `adopt_new_dirs`.
  - `sync_full` records the fingerprint and clears the pause after `build_report` inputs settle (before the `Change::sync` emit).
- `task/mod.rs` (`new_with_parent`), `task/order.rs` (before `board_pass`), `project/resolution.rs` (`resolve` hint), `server/events.rs` (watcher), `server/mod.rs` (hand the project handle to the hub).

## Contract changes
- Schema version moves up by one (append-only).
- SPEC: §5.2.1 gets new paragraphs on regressed files, git movement and the pause, and pre-mutation adoption; the "nothing adopts automatically" wording is narrowed to the empty-DB case. §7 gets the watcher's mirror detection, and §10 gets one line. One CHANGELOG line in the same commit.
- No new CLI flag, help text or markdown render, so `MD_FMT_VERSION` and the goldens stay. New stderr lines (read note, pause warning) and additive `--json` `regressed`.
- Exit codes: a paused mutation exits 2 (needs-attention); reads never change exit.

## Test plan
- Unit tests, git-free, in fabricated `.git` dirs as in `worktree.rs` tests: the fingerprint for a loose ref, a packed-refs fallback, detached HEAD, unborn, a linked worktree's gitdir/commondir split, the reftable marker, and malformed input giving `None`; `MoveClass` for each class.
- Store: history pruning at 32 and the `mirror_meta` round trip.
- `decide_drifted_file`: R1 hit, the latest hash not counted as regressed, an R2 subset, a diverged history becoming a conflict, a superset importing.
- `tests/checkout.rs`, real git, skipped without git (the `worktree_cli.rs` `git_available` pattern), all hermetic:
  - (a) `checkout old` after main edited X: mutating Y exits 2 with the pause warning; X's DB title is unchanged; `sync` reports X's `regressed` conflict; `checkout main` gives the next mutation exit 0 and no pause.
  - (b) `git stash` of an uncommitted generation: mutating X gives a regressed conflict and the DB keeps the newer state; `stash pop` is clean.
  - (c) Two clones in two hermetic worlds sharing a bare remote: B pulls A's edit plus a new directory; mutating an unrelated ticket imports and adopts (notes) and exits 0.
  - (d) A pull touching 30 tickets pauses; `sync` imports and exits 0.
  - (e) `sync --keep-file <path>` rolls back a regressed file.
  - (f) After HEAD moves, `ticket list` prints the stderr note and its stdout is byte-identical.
  - (g) A fresh DB still gets only the TCK-0102 hint.
- `tests/sse.rs`: a fabricated HEAD bump plus a new directory produce a `task` event within 3 ticks; a paused case produces a `sync` event.
- `tests/kill_points.rs` row 8: a poison hook aborts after the preflight imports and before the fingerprint record; the next run imports nothing new and `sync` exits 0.
- `tests/perf.rs`: `perf_head_move_check_under_budget`: on 10k tickets, a changed fingerprint with zero drift stays within 300 ms (×3 ceiling). The clean-sync budget stays 2 s. `scripts/e2e-loop.sh`: a git leg guarded by `command -v git` (commit, checkout the earlier commit, the mutation pauses, checkout back, clean).

## Step order
1. `git_state.rs` plus tests.
2. Migration and store helpers.
3. History recording in `write_mirror_file` and purge.
4. R1/R2 in `decide_drifted_file`, plus the `ConflictRecord` field and the audit priors.
5. Extract `adopt_new_dirs`, then `preflight`, then the hooks.
6. `sync_full` recording.
7. The `resolve` hint.
8. The watcher. It needs 0136's lock for concurrent safety, so land 0136 first or put this step behind it.
9. SPEC, CHANGELOG, ARCHITECTURE §3/§4 and the gates (`just check`, the embeddings leg, perf, e2e).

## Risks
- **R1 false positives.** A legitimate revert to earlier bytes (A→B→A pulled from a teammate) becomes a regressed conflict. Nothing is lost, and the reason names `--keep-file`. Old generations beyond the 32 kept per file, or bytes another clone generated, are not covered by R1; only R2 applies to them.
- **The mtime prefilter undercounts** writes within 2 s of our own, and tools that preserve mtimes (`cp -p`, `rsync -t`). This affects only the pause verdict; the per-file guard still runs at import time.
- **The DB is branch-unaware.** Tickets that exist only on another branch that was synced while checked out show as `missing` after switching back (today's behavior). `switch` pauses rather than adopting.
- **The watcher now writes the DB**, a first. It must hold the project mutex and the 0136 lock; its own commit bumps `data_version` and is announced via reconcile (normal path).
- **Integration with siblings:** 0128 changes the id-shape helpers that `adopt_new_dirs` uses; 0130 and 0131 must route their new files through R1/R2. 0131's grow-only regeneration of a log that lacks events must yield to a regressed verdict (and to the pause), or a checkout of an old branch gets dirtied anyway.

## Resolved questions (2026-11-13)

Decided by the owner; where the text above says otherwise, these win.

- **Bulk resolution:** no project-wide `--keep-db` form. The pause message tells the user to `git checkout` back to the branch the database matches, or resolve per ticket.
- **HEAD-moved note on reads:** no. Only the pause warning on mutations (and `ticket sync`) is printed; read commands stay silent.
