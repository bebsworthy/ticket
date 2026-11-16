---
id: TCK-33rh

title: 'Asset editing — replace bytes, caption, rename, versions and stable references'

status: backlog
closed:
status_changed: 2026-11-16T18:51:44Z

theme: core

release:

created: 2026-11-16T18:51:44Z

blocks: [TCK-8n07, TCK-sf0w, TCK-xfx1]

related: []

parent: TCK-2fpe

rank: 5832704
---

# Description

## From the user (epic TCK-2fpe, 2026-11-14)

> 6. **Editing.** Replace an asset's bytes or caption (new version, old one kept or tombstoned) — from the UI by the user, and from the CLI by an agent (`asset replace`/`asset update`); text assets (HTML/SVG/md) editable in place.

> 4. **Linking.** … stable references that survive renames.

## Problem

Today an asset can only be added, captioned (API only) or removed:

- No CLI verb sets a caption. `set_caption_with` (`assets.rs:548`) is reachable only through `PATCH …/assets/{aid}` (`server/api.rs:2068`). `AssetCommand` (`cli/mod.rs:914`) has only `add|list|get|remove`.
- No replace and no rename exist, and there is no version history.
- **Asset metadata never leaves the clone.** Ids come from a per-database counter (`a-%06d`, `store/assets.rs:39`, `reconcile_asset` at `:196`). Captions live only in the `assets` row, and no mirror file carries them. A fresh clone re-adopts the files, so it renumbers the ids and drops every caption (`mirror/assets.rs:210`: `caption` NULL). SPEC §4.6 says "a fresh clone + `ticket sync` rebuilds every row", but that holds for bytes only. So `a-000003` names different files in different clones, and an id-based reference would be meaningless.
- References are `assets/<filename>` and resolve by current filename only (`spa/src/lib/assetUrls.ts:19-27`, `render.ts:218,248`). Any rename breaks them.
- The comment at `store/assets.rs:235-237` says "a hand RENAME of the file imports as a rename of the row". That is false: the reconcile pairs rows to files by filename (`mirror/assets.rs:88-91`). A probe confirmed that a hand rename becomes a missing-file conflict plus a fresh adoption, and the caption is lost. TCK-8n07 fixes this.

## Scope

**In:** an asset event log that travels through git, hash ids, replace with versions, rename and caption edits from the CLI and the API, former-name resolution, the text-edit API, and SSE kinds.

**Out:**
- The UI (TCK-sf0w) and the picker and link syntax (TCK-xfx1).
- Type detection and kinds (TCK-4wqq, the blocker). This ticket consumes `detect_mime`, `AssetKind::is_text()`, `asset_response_headers` and `asset_reference`.
- Reconcile changes for renames, deletes and conflicts (TCK-8n07, which builds on the log defined here).
- Restoring old bytes from the CLI.

## Design

### 1. `assets.jsonl` (pending q-j0hg19s)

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

### 2. Storage (schema v22, append-only)

`STORAGE_SCHEMA_VERSION` takes the next free value at merge (21 today, `consts.rs:41`; expected 22). It is the only migration in the family: TCK-4wqq derives `kind` and adds no column.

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

### 3. Version model

- A replace keeps the same id. It is an `asset.replace` event and adds 1 to `version`.
- The file is overwritten in place, file-first: atomic write, then row and event. A crash leaves byte drift, which the reconcile already imports, so the file wins (`mirror/assets.rs:96-133`).
- Old bytes live in git history only (pending q-1x44yw9). Versions are the fold of `add` and `replace` events: n, sha8, size, at, by, and the name at the time.
- Remove keeps the tombstone and the events. The name becomes free.

### 4. Stable references (pending q-zs4442w)

- The canonical form stays `assets/<file>`. It renders on GitHub and in editors, and every existing document uses it. TCK-xfx1 owns image-vs-link syntax.
- A rename records the old name in `asset_names`.
- **Resolver rule:** a live asset's current name first. Otherwise, the most recent former name of a live asset.
- `AssetRow` (Rust `Asset` and `spa/src/api/types.ts:430`) gains `former_names: string[]`, `version: number` and `updated_at: string` (the latest add, replace, rename or caption stamp). TCK-sf0w reads all three.
- `assetUrlMap` (`spa/src/lib/assetUrls.ts:19`) maps current and former names. It appends `?v=<sha8>` to the byte URL for cache-busting; the route ignores the query. TCK-xfx1's `assetIndex` follows the same rule.
- TCK-5kha's `assets::doc_references_asset` (the brief's `linked` marker) also matches former names.
- `asset update --name` prints how many references in description, spec, comments and questions still spell the old name. This is informational: nothing is rewritten.
- **Compatibility with TCK-xfx1:** the reference grammar is unchanged. xfx1's `lib/assetRefs.ts` builder, the parsers at `render.ts:219/247`, and 4wqq's computed `AssetRow.reference` keep emitting and parsing `assets/<file>`. Only the name→asset lookup grows, to include former names.
- **By-name byte route (decided here, xfx1's proposal):** `GET /api/projects/{CODE}/tasks/{ID}/assets/by-name/<file>`.
  - It runs the same resolver (current name, then former names; tombstoned assets → 404) and serves through the same core as the `{aid}` byte route: sha256 verification, ETag/304, and TCK-4wqq's `asset_response_headers` unchanged (per-kind type, disposition and CSP; `?download=1`).
  - It gives a stable reference a natural URL, and lets an HTML asset's relative sibling loads (`<img src="chart.png">` from `assets/report.html`) resolve when the iframe's base is `…/assets/by-name/`.
  - `<file>` is a single percent-decoded segment, and the `sanitize_asset_filename` rules reject separators and `..`.
  - Read-only: every mutation stays on `{aid}`.

### 5. CLI (`AssetCommand`, `cli/mod.rs:914`)

```
ticket task <ID> asset replace <ASSET> <PATH>|- [--if-sha <prefix>]
ticket task <ID> asset update <ASSET> [--name FILE] [--caption TEXT]   # --caption '' clears
ticket task <ID> asset versions <ASSET>
```

- **`replace`** reuses add's capped read, sniff and empty rules. Extract `read_capped` from `assets.rs:90-130`.
  - It keeps the filename.
  - A stale `--if-sha` is a Conflict (exit 1).
- **`update`** needs at least one flag.
  - `--name` is sanitized (`sanitize_asset_filename`, `assets.rs:464`).
  - A name a live asset already holds is a Conflict, never a `-2` suffix.
  - A rename renames the file first (atomic rename plus `mirror_state` path move), then writes row and event.
- **Cores:** `replace_with`, `update_with` (subsumes `set_caption_with`) and `versions_with` in `assets.rs`. All take the lock, `ensure_unique_dir` and `import_pass`, as `add_with` does.
- `replace` and a rename both re-run TCK-4wqq's `detect_mime` with the (new) filename, so the kind can change.
- `SKILL.md`'s fenced command block (`skill/SKILL.md:66-69`) gains the three new leaves; `tests/engine/skill.rs:615` requires every live leaf to be listed.

### 6. API (`server/api.rs:171-178`)

- **`PUT …/tasks/{id}/assets/{aid}`:** the body is the raw bytes, under the 16 MiB cap.
  - Optional `If-Match: "<sha256>"`. A stale value answers 412 with `{current_sha256}`.
  - This is the "replace file" button and the text-editor save.
- **`PATCH …/assets/{aid}`:** `{caption?: string|null, filename?: string}`.
  - Absent must differ from `null`. Today's `Option<String>` (`api.rs:2078`) cannot tell them apart, so `{}` would clear the caption. Use a double option.
- **`GET …/assets/{aid}/versions`.**
- **`GET …/assets/by-name/<file>`** (§4). Register it before `{aid}` so `by-name` is never read as an asset id. A hash id can never be `by-name`.

**Text editing in place:** there is no new route. The editor fetches the existing byte route (`fetch(...).text()`; the attachment disposition does not matter to `fetch`), then PUTs with `If-Match`.
- The server accepts any bytes and re-sniffs, so the kind may change.
- TCK-4wqq's `AssetKind::is_text()` decides where the UI offers the editor. The editor UI itself is TCK-sf0w's.

### 7. SSE

- `asset` kinds become `created|updated|replaced|deleted|restored`. `updated` covers caption and rename.
- `replaced` carries `rev` = the new sha256 (the `Change.rev` slot, `server/events.rs:317`).
- The watcher fingerprint adds `version` (`events.rs:1674`). External writes stay id-less `changed`.

## Contract impact

- **SPEC:**
  - §4.6: ids, versions, log, former names. Fix the "rebuilds every row" claim.
  - §5.2: layout gains `assets.jsonl`.
  - §5.2.1: replay order is `ticket.md`/`spec.md` → `discussion.jsonl` → `assets.jsonl` → byte reconcile, and the log file policy.
  - §6: lines 608-611.
  - §7: routes and SSE.
  - §8: the `.gitattributes` block.
  - Bump the SPEC version and add a CHANGELOG line.
- **Goldens and `MD_FMT_VERSION`:**
  - `help-tree.txt` and `contract/cli_tree.rs`.
  - New `asset-replace.md`, `asset-update.md`, `asset-versions.md`.
  - A mirror golden for `assets.jsonl` lines.
  - The `.gitattributes` render.
  - Re-pin every golden that prints an asset id (`show-assets.md`, `asset-list.md`, `brief-assets.md` from TCK-4wqq and TCK-5kha): new rows print hash ids.
  - `MD_FMT_VERSION` takes the next free value at merge (expected 18).
- **Schema:** the next free version (expected 22), as above. `LOG_VERSION` is untouched; `ASSET_LOG_VERSION` = 1 is new.

## Order and contract numbers

Family merge order, with blockers in brackets: 1 TCK-payc → 2 TCK-4wqq → 3 TCK-5kha [4wqq] → 4 TCK-33rh [4wqq] → 5 TCK-97s7 [4wqq] → 6 TCK-8n07 [payc, 33rh] → 7 TCK-sf0w [33rh, 97s7] → 8 TCK-xfx1 [33rh, 97s7, sf0w]. 97s7 may run in parallel with 5kha and 33rh, and 8n07 in parallel with 97s7 and sf0w.

Every ticket takes **the next free number at merge**, never one written in a spec: the SPEC version (0.9.25 today), `MD_FMT_VERSION` (15 today, `render/mod.rs:200`) and `STORAGE_SCHEMA_VERSION` (21 today, `consts.rs:41`). This ticket moves the SPEC version, `MD_FMT_VERSION` and `STORAGE_SCHEMA_VERSION` (expected 0.9.29, 18 and 22).

## Acceptance criteria

1. Captions and ids survive a fresh clone plus `ticket sync`. Two clones adopting the same committed file get the same id.
2. `asset replace` keeps the id, adds 1 to `version`, and `asset versions` lists both versions.
3. `asset update --name` renames file, row and log. `assets/<old>` still renders in the SPA.
4. `--caption ''` clears the caption. PATCH `{}` changes nothing.
5. A PUT with a stale `If-Match` gets 412 and nothing is written.
6. Every failing command writes nothing.
7. A legacy `a-000012` still resolves.
8. `GET …/assets/by-name/<old>` serves the renamed asset's current bytes, with the same headers as the `{aid}` route. `..` and `a/b` are rejected (400), and a removed name gets 404.
9. Crash windows heal: replace leaves drift that imports; rename leaves a state 8n07's rename detection pairs.

## Test plan

- `tests/engine`:
  - `assets::` for replace, update and versions.
  - `store::assets` for migration, backfill and alias.
  - `mirror::` for `assets.jsonl` fold and replay: order independence, add dedupe, id-collision conflict.
- `tests/cli`: a new `assets.rs` (verbs, errors, `--if-sha`).
- `tests/server`: `api::assets` (PUT, 412, PATCH double option, versions, by-name headers equal the `{aid}` route's per kind) and `sse` (`replaced` with rev).
- vitest: a new `spa/tests/assetUrls.test.ts` (`assetUrlMap` maps former names; current names win).
- `tests/crash`: `kill_points`, replace and rename windows.
- `tests/contract`: goldens.
- `scripts/e2e-loop.sh`: caption and rename travel between clones.

## Gates

- `just check` and `cargo test --features embeddings`.
- The perf leg, because the import pass gains a log.
- `scripts/e2e-loop.sh`, because mirror behavior changes.
- `just e2e`, because the SPA's `AssetRow` and `assetUrlMap` change (a renamed asset's old reference still renders).
- One commit, `feat(TCK-33rh): …`.

## Risks and open points

- **q-j0hg19s, q-zs4442w, q-1x44yw9** are pending. The defaults above are the recommended options.
- **Backfill convergence** works only for an identical (ticket, filename, sha). Other pre-existing rows get distinct ids per clone. They merge as two assets on one name, which is TCK-8n07's collision conflict.
- **A former name reused by a new asset** resolves to the new asset (current names win).
- **Renamed references stop rendering on GitHub** (the q-zs4442w trade-off).
- **Version numbers:** each ticket takes the next free number at merge, so there is no race to coordinate.
