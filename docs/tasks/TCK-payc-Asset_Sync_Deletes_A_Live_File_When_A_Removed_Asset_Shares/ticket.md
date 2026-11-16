---
id: TCK-payc

title: Asset sync deletes a live file when a removed asset shares its name

status: done
closed: 2026-11-16T20:56:02Z
status_changed: 2026-11-16T20:56:02Z

theme: mirror-sync

release:

created: 2026-11-16T19:01:54Z

blocks: [TCK-8n07]

related: []

parent: TCK-2fpe

rank:
---

# Description

**Data-loss bug** (found while speccing TCK-8n07, reproduced in a throwaway project, 2026-11-16).

## Repro
1. `ticket task <ID> asset add x.txt`
2. `ticket task <ID> asset remove <aid>`
3. `ticket task <ID> asset add x.txt` (new bytes)
4. `ticket sync` → the **live** file is deleted; the live asset then reports a missing file (exit 2).

## Cause
The reconcile walks removed and live assets by id (`mirror/assets.rs:65,88`, `store/assets.rs:102`). The removed asset's cleanup claims the path of the live asset that now holds the same filename and deletes it.

Same root, sync resolution: `--keep-file` / `--keep-db` can pick a removed asset instead of the live one with the same name (`sync/resolve.rs:309,482`).

## Fix
Pair files to assets **by name, live first**: a removed asset claims a filename only when no live asset holds it. This applies both in the reconcile and in resolution lookups. This is step 2 of TCK-8n07's reconcile order, pulled forward as a standalone fix with no schema change. TCK-8n07 lists it as its defects 1 and 5 and builds on this fix (this ticket blocks it).

## Touch points
From TCK-8n07's audit, verified against the code:

| Where | Today | Change |
|---|---|---|
| `mirror/assets.rs:65` (`list_assets(id, true)`) and `sync/mod.rs:1191` (`list_all_assets_including_deleted`, grouped per ticket) | Both feed `reconcile_one` every row, tombstones included, in id order (`store/assets.rs:102`, `ORDER BY id`) | Unchanged inputs |
| `mirror/assets.rs:88` (the row loop in `reconcile_one`) | Each row claims its filename in order | First collect the live rows' filenames. A tombstoned row whose filename a live row holds is skipped: no claim, no file read, no delete, no conflict |
| `mirror/assets.rs:155-184` (tombstone + file present) | Deletes the file when its hash equals the path's recorded `mirror_state` hash — which, after the re-add, is the *live* file's hash | Reached only for a name no live row holds |
| `mirror/assets.rs:181-184` (tombstone + file gone) | `mirror_delete_path` on the shared path, dropping the live file's state row | Same skip |
| `sync/resolve.rs:309-311` (`--keep-file`) and `:480-484` (`--keep-db`) | `list_assets(&id, true)…find(filename)`: the first match by id, which can be the tombstone | A shared helper `live_first_by_name(rows, filename)`: the live row if any, else the most recently deleted tombstone |

The orphan pass (`mirror/assets.rs:197`, the `claimed` set) is unchanged: the live row still claims the name.

## Contract impact
- SPEC §5.2.1, the assets paragraph: one sentence ("a removed asset claims its filename only when no live asset holds it"). Bump the SPEC version and add a CHANGELOG line.
- No golden, `MD_FMT_VERSION`, schema, `LOG_VERSION` or CLI-tree change.

## Order and contract numbers

Family merge order, with blockers in brackets: 1 TCK-payc → 2 TCK-4wqq → 3 TCK-5kha [4wqq] → 4 TCK-33rh [4wqq] → 5 TCK-97s7 [4wqq] → 6 TCK-8n07 [payc, 33rh] → 7 TCK-sf0w [33rh, 97s7] → 8 TCK-xfx1 [33rh, 97s7, sf0w]. 97s7 may run in parallel with 5kha and 33rh, and 8n07 in parallel with 97s7 and sf0w.

Every ticket takes **the next free number at merge**, never one written in a spec: the SPEC version (0.9.25 today), `MD_FMT_VERSION` (15 today, `render/mod.rs:200`) and `STORAGE_SCHEMA_VERSION` (21 today, `consts.rs:41`). This ticket goes first and moves only the SPEC version (expected 0.9.26).

## Acceptance criteria
1. The repro leaves the live file, its row and its `mirror_state` row intact; `ticket sync` exits 0, and a second sync is clean.
2. With a live and a removed asset on one name, `--keep-file` / `--keep-db` act on the live one.
3. The existing path still works: a removed asset whose file lingers with the recorded hash (the removal's crash window) is finished, and one with replaced bytes is still a conflict.

## Tests
- `tests/engine/assets.rs`: the repro, through both `reconcile_ticket` (`mirror/assets.rs:47`, the pre-write pass) and the sync batch path; a second sync is clean. `reconcile_finishes_removal_windows_and_conflicts_on_replaced_files` (`:420`) stays green.
- `tests/cli` (`resolve.rs`): resolution picks the live asset.
- `tests/crash` (`kill_points`): the asset-removal kill window still heals.

## Gates
AGENTS.md Definition of done: `just check`, `cargo test --features embeddings`, the perf leg (the reconcile is the sync hot path) and `scripts/e2e-loop.sh` (sync behavior). One commit: `fix(TCK-payc): asset sync no longer deletes a live file when a removed asset shares its name`.
