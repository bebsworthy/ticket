---
id: TCK-5yyv

title: 'Asset log — ids, captions and history travel with the ticket'

status: done
closed: 2026-11-23T20:08:45Z
status_changed: 2026-11-23T20:08:45Z

theme: core

release:

created: 2026-11-23T17:58:30Z

blocks: [TCK-33rh]

related: []

parent: TCK-2fpe

rank:

assignee: claude-orchestrator
---

# Description

## Why

Split from TCK-33rh on 2026-11-23 (plan review): the log, the ids and the migration are the risky part of it, so they land alone, before the new commands. Epic TCK-2fpe items 4, 6 and 7 build on this.

## Problem

- **Asset metadata never leaves the clone.** Ids come from a per-database counter (`a-%06d`, `store/assets.rs:39`, `reconcile_asset`). Captions live only in the `assets` row, and no mirror file carries them. A fresh clone adopts the files again, so it renumbers the ids and drops every caption. Reproduced 2026-11-23: after `asset add` twice and one remove, the original shows `a-000002 … second` and a fresh clone plus `ticket sync` shows `a-000001 … -` for the same file.
- SPEC §4.6 says "a fresh clone + `ticket sync` rebuilds every row". That holds for bytes only.
- So an id means a different file in each clone, and nothing can refer to it.

## Decided
- **q-j0hg19s** (asked on TCK-33rh): a separate `assets.jsonl` per ticket.

## Scope

**In:** the asset event log and its travel through git, hash ids with legacy aliases, the migration, and the existing writes (add, caption PATCH, remove, adoption, imported byte drift) recording their events.

**Out:** new CLI verbs, API routes and SSE kinds (TCK-33rh), rename/delete/conflict reconcile (TCK-8n07), the UI (TCK-sf0w, TCK-xfx1). The log defines all its ops here, so TCK-33rh and TCK-8n07 add writers and no format change.

## Design

### 1. `assets.jsonl` (q-j0hg19s)

A new mirror file at `<dir>/assets.jsonl`, beside `discussion.jsonl`, never inside `assets/`. It has the same envelope, eid rule and HLC stamping as `discussion.jsonl`:

```
{"v":1,"eid":"…","at":"…","n":0,"op":"asset.add","id":"a-7k2m9xq","by":null,"file":"shot.png","sha256":"…","size":1234,"caption":null}
```

- **Versioning:** `ASSET_LOG_VERSION = 1`, a constant separate from `LOG_VERSION`.
- **Ops:**

  | Op | Payload |
  |---|---|
  | `asset.add` | `file, sha256, size, caption` |
  | `asset.replace` | `sha256, size, base` (the previous sha) |
  | `asset.rename` | `file, from` |
  | `asset.caption` | `caption` (`null` clears) |
  | `asset.remove` | none |
  | `asset.restore` | `sha256, size` (emitted only by TCK-8n07's C2 `--keep-file` resolution, when the bytes are on disk; there is no CLI or API restore) |

- **No `mime` in the log.** It is re-sniffed locally, so TCK-4wqq's detector can change without any log disagreement.
- **Fold.** The fold is pure and sorts by `(at,n,eid)`.
  - `add` creates the asset. The same id added twice with identical `file`+`sha256` keeps the earliest `at`, because two clones that adopt one committed file converge. Different content under one id is a log conflict.
  - `replace` moves the head and adds 1 to `version`. A replace to the current sha is a no-op.
  - `rename` sets `file` and records the former name.
  - `caption` is last-writer-wins.
  - `remove` and `restore` toggle `deleted_at`. Unlike a comment remove, an asset remove is not terminal.
  - Two live assets on one name after the fold is a conflict that TCK-8n07 resolves.
- **Why a separate file:** an old binary treats an unknown op in `discussion.jsonl` as a conflict on the whole log (`discussion.rs:761`). It ignores an unknown top-level file in a ticket directory. A separate file also keeps the two folds independent.
- **Shared code:** generalize `discussion.rs`'s `Event`, `parse_line`, eid and `next_stamp` into an `eventlog` core used by both logs. `mirror/discussion.rs`'s read, import and write become generic over the file.
- **`.gitattributes`:** the managed block gains `<task_dir>/**/assets.jsonl merge=union` (`project/gitattributes.rs:40-49`).

### 2. Storage (one append-only migration)

`STORAGE_SCHEMA_VERSION` takes the next free value at merge (21 on 2026-11-23, `consts.rs:41`). It is the only migration in the family: TCK-4wqq derives `kind` and adds no column.

- `asset_events(ticket, eid PRIMARY KEY, at, n, line)`, the `discussion_events` shape (`store/schema.rs:310`).
- `asset_aliases(alias PRIMARY KEY, id)`.
- `asset_names(ticket, name, asset, since, PRIMARY KEY(ticket,name,asset))` for former names.
- `assets` gains `version INTEGER NOT NULL DEFAULT 1`, `updated_at`, `updated_by`.
- **Backfill (post_fn):**
  - Every row is re-keyed to a derived id: `a-` + base32(sha256("ticket-asset-id-v1\0{ticket}\0{filename}\0{sha256}\0{seed}")), using `id_len` and the `derive_id` loop (`discussion.rs:476`). Two clones holding the same committed file derive the same id.
  - The legacy id becomes an alias, and the backfill emits `add` (+`caption`, +`remove` for tombstones).
  - The files appear on the next `ticket sync` (the TCK-0131 catch-up).
- **New ids:**
  - `asset add` draws a random hash id (the comment draw).
  - Adoption uses the derived id.
  - Every typed id (CLI and API `{aid}`) resolves through `asset_aliases`.
- All SQL stays in `store/assets.rs`. Every write reindexes FTS.

### 3. Existing writes

- `asset add`, the caption `PATCH` and `asset remove` write row and event in one transaction, file first, as today.
- Adoption emits `asset.add` with the derived id. Byte drift that the reconcile imports today (the file wins) emits `asset.replace`, so row and log never disagree.
- `by` comes from `stamp_actor`, like `discussion.jsonl` (TCK-rcvp lands first).
- `AssetRow` (Rust `Asset`, `spa/src/api/types.ts`) gains `version: number`, `updated_at: string` and `former_names: string[]`, all read from the fold. Nothing in the SPA uses them yet.
- Other clones' `assets.jsonl` lines replay before the byte reconcile.

## Contract impact

- **SPEC** §4.6 (ids, log; fix "rebuilds every row"), §5.2 (layout gains `assets.jsonl`), §5.2.1 (replay order `ticket.md`/`spec.md` → `discussion.jsonl` → `assets.jsonl` → byte reconcile), §8 (`.gitattributes`). Bump the SPEC version, add a CHANGELOG line with the upgrade note below.
- **Goldens and `MD_FMT_VERSION`:** re-pin every golden that prints an asset id (`show-assets.md`, `asset-list.md`, `brief-assets.md`), a mirror golden for `assets.jsonl` lines, the `.gitattributes` render.
- **Schema:** the next free version. `LOG_VERSION` is untouched; `ASSET_LOG_VERSION` = 1 is new.
- **CLI tree:** no change.

## Order and contract numbers

Done: TCK-payc, TCK-4wqq, TCK-5kha, TCK-97s7. What is left: TCK-rcvp → TCK-5yyv → TCK-33rh, then TCK-8n07 in parallel with TCK-sf0w → TCK-xfx1. Every ticket takes the next free number at merge (on 2026-11-23: SPEC 0.9.41, `MD_FMT_VERSION` 18, `STORAGE_SCHEMA_VERSION` 21). This ticket moves all three.

## Acceptance criteria

1. Captions and ids survive a fresh clone plus `ticket sync`. Two clones adopting the same committed file get the same id.
2. A legacy `a-000012` still resolves, in the CLI and in the API.
3. The fold is order-independent; the same `add` in two clones converges; one id with two contents is a log conflict.
4. Every asset write leaves row and log agreeing, and a failing command writes nothing.
5. The migration runs on a copy of a project with tombstones, duplicate names and over 100 assets: no file changes, every caption kept, and a second run changes nothing.
6. A binary from before this ticket ignores `assets.jsonl`, and adoption of its files by the new one converges.

## Test plan

- `tests/engine`: `store::assets` (migration, backfill, alias), `mirror::` (fold and replay, add dedupe, id collision).
- `tests/cli`: caption and id travel between two clones; `tests/server`: `api::assets` by legacy and new id.
- `tests/crash`: `kill_points` between file, row and event.
- `tests/contract` goldens. `scripts/e2e-loop.sh`: a caption travels between clones.

## Gates

- `just check`, `cargo test --features embeddings`, the perf leg (the import pass gains a log), `scripts/e2e-loop.sh`, `just e2e` (the SPA's `AssetRow` type).
- One commit, `feat(TCK-5yyv): …`.

## Risks

- **The migration gives every asset a new id.** On 2026-11-23 the registered projects held about 170 asset files besides this one's (108 in BRL). Run it on copies of those databases before installing.
- **Upgrade together:** once a database is migrated, an older `ticket`, a running server included, cannot open it. Install, then restart the server (Ticket.app offers that).
- **Backfill converges** only for an identical (ticket, filename, sha). Other existing rows get distinct ids per clone and merge as two assets on one name, which is TCK-8n07's collision conflict.
- **Legacy aliases are per clone,** because the old counters were: `a-000003` written in a text resolves to this clone's old `a-000003`.
