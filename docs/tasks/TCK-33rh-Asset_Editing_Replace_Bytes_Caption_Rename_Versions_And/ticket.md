---
id: TCK-33rh

title: 'Asset editing — replace bytes, caption, rename, versions and stable references'

status: done
closed: 2026-11-23T22:07:01Z
status_changed: 2026-11-23T22:07:01Z

theme: core

release:

created: 2026-11-16T18:51:44Z

blocks: [TCK-8n07, TCK-sf0w, TCK-xfx1]

related: []

parent: TCK-2fpe

rank:

assignee: claude-orchestrator
---

# Description

## From the user (epic TCK-2fpe, 2026-11-14)

> 6. **Editing.** Replace an asset's bytes or caption (new version, old one kept or tombstoned) — from the UI by the user, and from the CLI by an agent (`asset replace`/`asset update`); text assets (HTML/SVG/md) editable in place.

> 4. **Linking.** … stable references that survive renames.

## Decided (2026-11-23)
- **q-zs4442w:** references stay `assets/<file>`; former names keep resolving.
- **q-1x44yw9:** old bytes live in git history only, plus a local safety copy on replace (§3).
- The log, the ids and the migration moved to **TCK-5yyv** (q-j0hg19s), which blocks this ticket.

## Problem

Today an asset can only be added, captioned (API only) or removed:

- No CLI verb sets a caption. `set_caption_with` (`assets.rs:548`) is reachable only through `PATCH …/assets/{aid}` (`server/api.rs:2068`). `AssetCommand` (`cli/mod.rs:914`) has only `add|list|get|remove`.
- No replace and no rename exist, and there is no version history.
- References are `assets/<filename>` and resolve by current filename only (`spa/src/lib/assetUrls.ts:19-27`, `render.ts:218,248`). Any rename breaks them.
- The comment at `store/assets.rs:235-237` says "a hand RENAME of the file imports as a rename of the row". That is false: the reconcile pairs rows to files by filename (`mirror/assets.rs:88-91`). A probe confirmed that a hand rename becomes a missing-file conflict plus a fresh adoption, and the caption is lost. TCK-8n07 fixes this.

## Scope

**In:** replace with versions, rename and caption edits from the CLI and the API, former-name resolution, the text-edit API, SSE kinds, and the skill text. It writes TCK-5yyv's events.

**Out:**
- The UI (TCK-sf0w) and the picker and link syntax (TCK-xfx1).
- Type detection and kinds (TCK-4wqq, the blocker). This ticket consumes `detect_mime`, `AssetKind::is_text()`, `asset_response_headers` and `asset_reference`.
- Reconcile changes for renames, deletes and conflicts (TCK-8n07, which builds on TCK-5yyv's log too).
- Restoring old bytes from the CLI.

## Design

(§1 and §2, the log and the storage, are TCK-5yyv.)

### 3. Version model

- A replace keeps the same id. It is an `asset.replace` event and adds 1 to `version`.
- The file is overwritten in place, file-first: atomic write, then row and event. A crash leaves byte drift, which the reconcile already imports, so the file wins (`mirror/assets.rs:96-133`).
- **Before overwriting, the old bytes are copied to `.ticket/lost+found/`** (the resolver's archive, never pruned, not committed), and the command prints where. Bytes replaced before a commit are in no git history, so without this they would be gone. The same copy covers a text save through `PUT`.
- Old bytes otherwise live in git history only (q-1x44yw9). Versions are the fold of `add` and `replace` events: n, sha8, size, at, by, and the name at the time.
- Remove keeps the tombstone and the events. The name becomes free.

### 4. Stable references (q-zs4442w)

- The canonical form stays `assets/<file>`. It renders on GitHub and in editors, and every existing document uses it. TCK-xfx1 owns image-vs-link syntax.
- A rename records the old name in `asset_names`.
- **Resolver rule:** a live asset's current name first. Otherwise, the most recent former name of a live asset.
- `AssetRow` already carries `former_names`, `version` and `updated_at` (TCK-5yyv). TCK-sf0w reads all three.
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
- `SKILL.md`'s fenced command block (`skill/SKILL.md:66-69`) gains the three new leaves; `tests/engine/skill.rs` requires every live leaf to be listed.
- **The skill's "Agreed artifacts" section stays as it is in substance** ("Superseded versions stay … never remove the old one"). It gains one sentence: `asset replace` is for drafts and corrections; a new *agreed* version is a new asset, because a replace leaves the old bytes only in git history.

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

- **SPEC:** §4.6 (versions, former names), §6 (the asset verbs), §7 (routes and SSE), §9 (the skill line). Bump the SPEC version and add a CHANGELOG line.
- **Goldens and `MD_FMT_VERSION`:**
  - `help-tree.txt` and `contract/cli_tree.rs`.
  - New `asset-replace.md`, `asset-update.md`, `asset-versions.md`.
  - `MD_FMT_VERSION` takes the next free value at merge.
- **Schema:** no change (TCK-5yyv).

## Order and contract numbers

Done: TCK-payc, TCK-4wqq, TCK-5kha, TCK-97s7. What is left: TCK-rcvp → TCK-5yyv → TCK-33rh, then TCK-8n07 in parallel with TCK-sf0w → TCK-xfx1. TCK-rcvp goes first because log lines are never rewritten, so the new asset log should name agents correctly from its first line.

Every ticket takes **the next free number at merge**, never one written in a spec. On 2026-11-23 they were SPEC 0.9.41, `MD_FMT_VERSION` 18 and `STORAGE_SCHEMA_VERSION` 21. This ticket moves the SPEC version and `MD_FMT_VERSION`.

## Acceptance criteria

1. A replace leaves the old bytes in `.ticket/lost+found/` and says where, also when they were never committed.
2. `asset replace` keeps the id, adds 1 to `version`, and `asset versions` lists both versions.
3. `asset update --name` renames file, row and log. `assets/<old>` still renders in the SPA.
4. `--caption ''` clears the caption. PATCH `{}` changes nothing.
5. A PUT with a stale `If-Match` gets 412 and nothing is written.
6. Every failing command writes nothing.
7. The new verbs accept a legacy `a-000012`.
8. `GET …/assets/by-name/<old>` serves the renamed asset's current bytes, with the same headers as the `{aid}` route. `..` and `a/b` are rejected (400), and a removed name gets 404.
9. Crash windows heal: replace leaves drift that imports; rename leaves a state 8n07's rename detection pairs.

## Test plan

- `tests/engine`: `assets::` for replace (the safety copy included), update and versions.
- `tests/cli`: a new `assets.rs` (verbs, errors, `--if-sha`).
- `tests/server`: `api::assets` (PUT, 412, PATCH double option, versions, by-name headers equal the `{aid}` route's per kind) and `sse` (`replaced` with rev).
- vitest: a new `spa/tests/assetUrls.test.ts` (`assetUrlMap` maps former names; current names win).
- `tests/crash`: `kill_points`, replace and rename windows.
- `tests/contract`: goldens.
- `scripts/e2e-loop.sh`: a replace and a rename travel between clones.

## Gates

- `just check` and `cargo test --features embeddings`.
- `scripts/e2e-loop.sh`, because mirror behavior changes.
- `just e2e`, because the SPA's `AssetRow` and `assetUrlMap` change (a renamed asset's old reference still renders).
- One commit, `feat(TCK-33rh): …`.

## Risks and open points

- **A former name reused by a new asset** resolves to the new asset (current names win).
- **Renamed references stop rendering on GitHub** (the q-zs4442w trade-off).

> File and line references date from 2026-11-16 unless they say otherwise; find the symbol, not the line.
