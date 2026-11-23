---
id: TCK-8n07

title: 'Asset import and sync — adopt, rename/delete reconcile, conflicts, cross-branch merge'

status: done
closed: 2026-11-23T22:54:07Z
status_changed: 2026-11-23T22:54:07Z

theme: mirror-sync

release:

created: 2026-11-16T18:51:44Z

blocks: []

related: []

parent: TCK-2fpe

rank:

assignee: claude-orchestrator
---

# Description

## From the user (epic TCK-2fpe, 2026-11-14)

> 7. **Import / sync.** Hand-added or git-pulled files under `assets/` adopt cleanly, renames/deletes reconcile, conflicts surface with the usual two commands; the merge story for binary assets across branches.

Builds on TCK-5yyv (the `assets.jsonl` log, hash ids) and TCK-33rh (replace, rename, former names). Every "event" below is an op of that log. Builds on **TCK-payc** (a blocker), which fixes defects 1 and 5 below on their own; this ticket does not re-spec them.

## Decided (2026-11-23)
- **q-xsyca51:** a file that disappears by hand stays a conflict; `--keep-file` accepts the deletion.
- **q-bfxkbtf:** the managed `.gitattributes` block gains `<task_dir>/**/assets/** -merge`. C4 stays, for markers that come from elsewhere or from before the block.

## Problem: what the reconcile does today

Every claim below was verified, and the probes ran in a hermetic world.

| Case | Behavior today | Where |
|---|---|---|
| Orphan file | Adopted: sniffed and hashed, counter id, caption NULL | `mirror/assets.rs:194-224`, `store/assets.rs:189-230`; directory adoption `mirror/import.rs:2450-2454,2553,2571`; sync pass `sync/mod.rs:1186-1263`; pre-write `mirror/mod.rs:1246-1258` |
| Hand-replaced bytes | The file wins; filename and caption kept | `mirror/assets.rs:96-133` |
| Live row, missing file | Conflict | `mirror/assets.rs:138-151` |
| Tombstone + file | Finished if the bytes match the recorded hash, otherwise a conflict | `:155-184` |
| Strays | Dotfiles, `.tmp*` and subdirectories ignored | `:277-282` |
| Paused HEAD move | Asset reconcile waits | SPEC §5.2.1 |
| Duplicate directories | Skipped | `mirror/duplicates.rs` |
| Directory rename | `mirror_state` follows | `store/mirror_state.rs:138-141` |

### Defects found

Defects 2, 4, 6 and 7 were reproduced again on 2026-11-23 (`e88c722`). Defect 3 was not re-checked.

1. **Data loss (verified; fixed by TCK-payc).** The reconcile iterates rows including tombstones in id order (`mirror/assets.rs:65,88`; `store/assets.rs:102`). Reproduce it with `asset add x.txt`, `asset remove`, `asset add x.txt` (new bytes), then `ticket sync`:
   - The tombstoned `a-000001` "finishes its removal", because the recorded hash for the path is the *new* file's.
   - That deletes the live file, and `a-000002` then reports missing.
2. **A hand rename is not detected (verified).** The result is an adopted new row plus a missing-file conflict, and the caption is lost. The comment at `store/assets.rs:235-237` claims the opposite.
3. **`--keep-db` on a missing-file conflict writes, then fails.** It drops the `mirror_state` row and removes or archives the file before discovering the row is live (`sync/resolve.rs:466-497`). That violates SPEC §10. The message also embeds stray spaces (`:493`, a missing `\`).
4. **`--keep-file` on a missing file errors.** It cannot read the file (`sync/resolve.rs:287-292`), although the report prints it as a resolution.
5. **Resolution picks tombstones (fixed by TCK-payc).** Both resolutions pick a row by filename *including tombstones* (`resolve.rs:309-311,480-484`), so they can act on a tombstone instead of the live row.
6. **Over-count.** The report said `conflicts: 2` for one asset record in both probes. The likely cause is `uncounted_conflicts` (`sync/mod.rs:770`) counting it again.
7. **No travel.** Ids and captions never travel (see TCK-5yyv). Today's "asset id counter collisions" therefore never surface: ids are clone-local and meaningless across clones.

## Scope

**In:** fix defects 2, 3, 4 and 6 (1 and 5 land in TCK-payc), rename detection, delete reconcile, the conflict set with `--keep-file`/`--keep-db`, text-asset and git-lfs guards, and the cross-branch story with tests.

**Out:** new CLI verbs and the UI.

## Design

### Reconcile order

This runs per ticket, inside `reconcile_one`.

1. Replay `assets.jsonl` (TCK-5yyv). Other clones' renames, removes and replaces land first.
2. **Pair files with assets by name:**
   - Live holders first.
   - A tombstone claims a name only when no live asset holds it. TCK-payc lands this rule; the rewrite here keeps it.
3. For each live asset:
   - **Clean:** nothing to do.
   - **Drift:** the file wins. The reconcile emits `asset.replace` as bookkeeping, with no `modified_at` bump.
   - **Missing:** goes to step 4.
4. **Rename detection.**
   - Candidates: orphan files (no holder) and live assets whose file is missing.
   - An orphan pairs with an asset when its sha256 is in that asset's **version history** (any `add`/`replace` sha), and the pairing is 1:1. That means exactly one candidate asset for the orphan, and exactly one orphan for the asset.
   - A pair is a rename: an `asset.rename{from,file}` event, then the row filename, the `asset_names` former name and the `mirror_state` path move. If the sha is not the head, a `replace` follows.
   - Report: `renamed: <old> → <new>`. This is an `ImportNote` with fields `["renamed"]` (and `--json` `renamed: {from, to, asset}`).
   - Ambiguous pairings never guess. The orphans adopt, the assets stay missing, and the conflict reason names the candidates.
5. Remaining orphans adopt with TCK-5yyv's derived id and an `asset.add` event, so concurrent adoption converges.
6. **Missing and deleted:**
   - If the fold says removed (another clone ran `asset remove`), there is nothing to do: the deletion arrived with its event.
   - Otherwise it is conflict C1 (q-xsyca51).

### Guards

These are never imported, never adopted, and count as attention.

- **Git-lfs pointer:** under 1 KiB and starts with `version https://git-lfs.github.com/spec/v1`. Reason: `run git lfs pull`.
- **Conflict markers in a text asset:** `AssetKind::is_text()` (TCK-4wqq), with a line starting `<<<<<<< ` … `>>>>>>> `. This is C4.

### Conflicts

The path is always the asset file path.

| | Condition | `--keep-file` | `--keep-db` |
|---|---|---|---|
| C1 | Live asset, file missing, no remove event | The deletion wins: tombstone + `asset.remove` | Refuse (exit 1, writes nothing). The engine never fabricates bytes. Names `git checkout -- <path>` / `git log --all -- <path>` |
| C2 | Tombstone holds the name, file has other bytes (today's case) | `asset.restore` + `replace` (`restore_asset_with_bytes`) | Archive to `.ticket/lost+found/`, delete the file (today) |
| C3 | Two or more live assets on one name after a log merge | The asset whose history contains the file's sha keeps the name (none matches → the latest-changed takes the bytes as a `replace`). The others get `asset.remove`, and a note names each sha plus `git log --all -- <path>` | The others are renamed `<stem>-2.<ext>`… (rename events). Each is then C1 until its bytes are restored (`git show <rev>:<path> > <new>`), or rename detection pairs them |
| C4 | Text asset with conflict markers | Import as-is | Refuse, naming `git checkout --ours\|--theirs -- <path>` |
| C5 | `assets.jsonl` unparseable, bad eid, or same id with different `add` | Replay once it parses | Archive and rewrite from the DB (the `discussion.jsonl` rule) |

**Resolver changes:**
- Every resolver checks before writing (defect 3). The **live row first** lookup (defect 5) is TCK-payc's and stays.
- A missing file is resolvable (defect 4).
- `--keep-db <ID>:assets.jsonl` works like `discussion.jsonl`.

### Cross-branch merge story

Two branches each add or replace assets on one ticket:

- **(a) Different names on each side.** git merges clean, the logs union, and both assets are live. Hash ids do not collide (birthday-bounded, `id_len`). A real collision is C5.
- **(b) Same name added on both sides.** git reports an add/add binary conflict before ticket sees anything.
  - Pick one side (`git checkout --ours|--theirs`): C3 afterward.
  - Keep both (`git show :3:<path> > <dir>/assets/<stem>-theirs.<ext>`): rename detection pairs the second file to its asset automatically, with no conflict.
- **(c) Both sides replace one asset.** git reports a binary modify/modify conflict, and the user picks a side. The kept sha is in the asset's history, so the file wins (`replace` back to it if it is not the fold head). No conflict.
- **(d) Rename on one side, replace on the other.** git reports modify/delete. Either kept file pairs by version history in step 4.
- **(e) Remove on one side, replace on the other.** git reports modify/delete. Keeping the file gives C2; deleting it is clean.
- **(f) Text assets edited on both sides.** git's text merge writes markers into SVG or HTML. With `-merge` (q-bfxkbtf) git no longer does: it keeps your side and marks the path conflicted. Markers that still arrive are C4.
- **Worktrees** share the main checkout's database; mirror writes land in M (existing behavior). Branch switches pause as today.

## Contract impact

- **SPEC:**
  - §4.6 and §5.2.1: rewrite the "Assets ride the same engine" paragraph with the order, renames, guards and C1–C5.
  - §10: asset integrity.
  - §8: the `.gitattributes` block (`-merge`), and its render golden.
  - Bump the SPEC version and add a CHANGELOG line.
- **Goldens and `MD_FMT_VERSION`:** the sync report gains a `renamed:` line and new reason texts. `MD_FMT_VERSION` takes the next free value at merge.
- **Schema:** no change beyond TCK-5yyv.
- **CLI tree:** no change.

## Order and contract numbers

Done: TCK-payc, TCK-4wqq, TCK-5kha, TCK-97s7. What is left: TCK-rcvp → TCK-5yyv → TCK-33rh, then TCK-8n07 in parallel with TCK-sf0w → TCK-xfx1. TCK-rcvp goes first because log lines are never rewritten, so the new asset log should name agents correctly from its first line.

Every ticket takes **the next free number at merge**, never one written in a spec. On 2026-11-23 they were SPEC 0.9.41, `MD_FMT_VERSION` 18 and `STORAGE_SCHEMA_VERSION` 21. This ticket moves the SPEC version and `MD_FMT_VERSION`; no schema change.

## Acceptance criteria

1. TCK-payc's regression (remove, re-add the same name, sync: clean, file intact) still passes after the reconcile rewrite.
2. A hand `mv a.png b.png`, then sync: `renamed:`, same id, caption kept, and `assets/a.png` still resolves.
3. Two-clone cases (a)–(e) end in the states above.
4. A failing `--keep-*` writes nothing.
5. Conflict counts equal the number of records.
6. Lfs pointers and marker files are never imported.

## Test plan

- `tests/engine`, `assets::`:
  - Defect regressions 2, 3, 4 and 6 (TCK-payc owns 1 and 5; its tests must stay green through the reconcile rewrite).
  - Rename detection: unique, ambiguous, version-history hit.
  - C1–C5 resolutions.
  - Guards.
- `tests/cli`:
  - `resolve.rs` and `sync.rs`: report lines, exits, `--json`.
  - `e2e_loop.rs`: cases (a)–(e) with real git merges.
- `tests/crash`, `kill_points`: rename mid-flight.
- `tests/server`, `sse/external`: the reconcile rename announces `asset changed`.
- `tests/contract`: goldens.

## Gates

- `just check` and `cargo test --features embeddings`.
- The perf leg, because the sync hot path gets rename hashing only for orphans.
- `scripts/e2e-loop.sh`.
- One commit, `fix(TCK-8n07): …`.

## Risks and open points

- **`-merge` reaches an existing project only once someone re-runs `ticket init` there** and commits the block. Until then git still writes markers: C4.
- **A hand rename that also edits the bytes** is not detected: it adopts plus C1. `--keep-file` on C1 accepts the deletion, and the caption is lost. A later `asset update <aid> --relink <file>` verb could fix that, but it is out of scope.
- **Defect 1 is live data loss today.** It is split out as TCK-payc and ships first, with no schema change.

> File and line references date from 2026-11-16 unless they say otherwise; find the symbol, not the line.
