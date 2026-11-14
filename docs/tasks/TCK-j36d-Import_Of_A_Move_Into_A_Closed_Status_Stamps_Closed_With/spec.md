# Imported close keeps the move's time in `closed_at`

## Problem

When an import applies a status move into a Closed status (`done`/`canceled`), for example a `git pull` of another clone's move, a merge-driver result, or a resolved `ticket.md` conflict, `closed_at` is set to the **import time**. `status_changed_at` correctly takes the file's stamp (TCK-0108/0118), so the two values, which SPEC §4.1 says coincide on close, drift apart. Consequences:

- The importing clone regenerates `ticket.md` with its own `closed:` value, so `git status` shows a spurious diff, and the next push and pull churns the line back and forth.
- `closed_at` is revision-covered (`src/hashes.rs:134`), so **the two clones' revisions for the same content disagree**. Stale-revision checks and embedding staleness then see a change that never happened.
- Closed-column order (`closed_at DESC`, q-000019) differs between clones.

## Root cause

Import never feeds a close time to the store. The store derives one from `now`:

- `src/mirror/import.rs:1585-1606`: on a status change, the importer passes only `status_stamp` (the file's `status_changed:` when it moved). `src/mirror/import.rs:1611-1622` passes the folded `history.log` as `history_edit`. Both reach `Store::update_ticket_imported` (`src/mirror/import.rs:1814-1819`). The parsed `closed:` line is never read on this path, which matches SPEC §5.2.1 ("a stamp-only edit is ignored, like `closed:`").
- `src/store/tickets.rs:1690-1698` (`update_ticket_tx`): on entering a closed status, `closed_at = Some(modified_at)`, where `modified_at` is `monotonic_after(old, now_utc())` (`:1680-1684`). That is the import time.
- In the same function, `status_changed_at` is set from `status_stamp` (`:1703-1705`), or from the imported history's last entry (`:1713-1737`, `status_changed_at = last.at`). `closed_at` is computed **before** both, and from neither.

Adoption (`src/mirror/import.rs:2249-2255`) already takes `closed:` from the file, so the bug is limited to the update path. The CLI/API path is correct by construction: there, the stamp is `modified_at`.

Test dodge: `tests/history_log.rs:264-266` (`concurrent_moves_of_one_ticket_union_merge_the_log`) moves B to `backlog` on purpose ("a pulled CLOSE still stamps `closed:` with the import time").

## Proposed change

The change is in the store only. `closed_at` is the moment the ticket entered its closed status, i.e. the resolved `status_changed_at`.

In `update_ticket_tx` (`src/store/tickets.rs`), move the `closed_at` computation **after** `status_changed_at` and the history override are settled, and change the rule to:

```
closed_at = if new_closed {
    if status_changed || history_override.is_some() || old.closed_at.is_none() {
        Some(status_changed_at.clone())   // the entering stamp, not now
    } else {
        old.closed_at.clone()             // unchanged closed status keeps it
    }
} else { None }                           // reopen / open status clears (unchanged)
```

- The CLI/API paths do not change behaviour: there, `status_changed_at == modified_at`.
- Import with a moved `status_changed:` gives `closed_at` = the file's stamp. Import with a replaced history gives `closed_at` = the last entry's `at`. Both match the clone that made the move.
- A hand edit of `status:` alone (stamp left at the DB value, no history change) still stamps now, the same as `status_changed_at` today.
- A history-only edit of an already-closed ticket keeps `closed_at` equal to the moved `status_changed_at`, so the coincidence invariant holds.
- closed→closed (canceled→done) refreshes to the entering stamp. Reopen clears `closed_at` (unchanged behaviour).
- The `closed:` line stays **non-importable** (see the question on this ticket). It is derived, never an independent input. That avoids a new import surface, and a hand-edited `closed:` that disagrees with `status_changed:` cannot split the invariant.

The importer, the merge driver (`src/mirror/merge.rs:197-203` already merges `status`/`closed`/`status_changed` as one tuple) and adoption all stay as they are.

## Contract impact

- **SPEC §4.1**, `closed_at` row: say it equals `status_changed_at` at the moment of entering Closed. That covers imports, which take the move's stamp, not the import time.
- **SPEC §5.2.1**, `status_changed:` on import paragraph: one sentence saying `closed_at` follows the applied stamp. `closed:` stays ignored on import.
- CHANGELOG line.
- Goldens / `MD_FMT_VERSION`: none (output format unchanged). Schema: none (no migration). Existing rows are not rewritten. A row already carrying an import-time `closed_at` converges on the next imported move or close. No backfill (see the question).

## Test plan

- **Store unit tests** (`store/tickets.rs` tests) for `update_ticket_imported`:
  - into `done` with `status_stamp = S` gives `closed_at == status_changed_at == S`;
  - with a history override ending `done@S` gives `closed_at == S`;
  - with no stamp (hand edit) gives `closed_at == modified_at` (now);
  - done→canceled with stamp `S2` gives `closed_at == S2`;
  - done→todo gives `closed_at == None`;
  - a plain `update_ticket` close still gives `closed_at == modified_at`.
- **Two clones, real git** (`tests/history_log.rs`):
  - New test `pulled_close_keeps_the_movers_closed_stamp`: A moves to `done`, commits; B pulls and runs sync. Assert B's `closed_at == A's closed_at`, B's revision == A's, `ticket.md` bytes identical, `git status --porcelain` empty in B.
  - Same for `canceled`, and for a done→canceled refresh.
  - Flip `concurrent_moves_of_one_ticket_union_merge_the_log` to move B to `done` (drop the dodge comment). After resolution, assert `closed_at == status_changed_at == the log's last entry` and a clean tree.
  - Both clones move the same ticket to `done` at different seconds and merge. The driver takes the earlier stamp; after sync on both sides, assert both clones converge on equal `closed_at` and revision and a clean tree.
- Re-run `tests/shared_state_sync.rs`, `checkout.rs`, `merge_driver.rs`, `kill_points.rs` and `scripts/e2e-loop.sh` (sync/mirror behavior).

## Done criteria

- A pulled close produces no `ticket.md` diff and equal revisions on both clones. All the tests above pass.
- `just check` green; `cargo test --features embeddings` green; `scripts/e2e-loop.sh` green.
- SPEC §4.1 and §5.2.1 and the CHANGELOG are updated in the same commit, `feat(TCK-j36d): …`.
