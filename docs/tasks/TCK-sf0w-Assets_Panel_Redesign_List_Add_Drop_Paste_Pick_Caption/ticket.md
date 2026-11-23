---
id: TCK-sf0w

title: 'Assets panel redesign — list, add (drop/paste/pick), caption, rename, replace, remove'

status: done
closed: 2026-11-23T23:10:41Z
status_changed: 2026-11-23T23:10:41Z

theme: web-ui

release:

created: 2026-11-16T18:51:44Z

blocks: [TCK-xfx1]

related: []

parent: TCK-2fpe

rank:

assignee: claude-orchestrator
---

# Description

## From the user

> 2. **Asset UI.** The current panel is poor; redesign how a ticket's assets are listed, added (drop, paste, pick), captioned, renamed and removed.

> Split into child tickets before implementing; agree the UI with a mockup (and attach it — see TCK-5kha).

(Epic TCK-2fpe, 2026-11-14.)

## Decided (2026-11-23)
- **q-emmywsy:** remove is one click with an 8-second Undo toast.
- **q-6t0902h:** the mockup is approved as drawn (Boyd in chat): [Assets panel mockup](assets/sf0w-mockup.html), [screenshot](assets/mock.png).

## Problem

`spa/src/components/AssetsPanel.svelte` (380 lines, TCK-0088) is a 2-column `auto-fill minmax(120px)` grid squeezed into the ~270px detail sidebar (`Detail.svelte:1791`; the peek drawer reuses Detail with `embedded`, whose `.side` stacks under the body, `Detail.svelte:1877-1887`). Audited in a dev world (screenshots `today-*.png`):

- Only raster images get a visual (`isImage`, `AssetsPanel.svelte:70`). Every other kind is a blue underlined `▸ filename` download link, then the **filename repeated** in a mono meta line with size and 8 hex digits of sha256 (`:207-209`). The hash is noise; the name wraps mid-word (`word-break: break-all`).
- Each cell shows 3–4 loose ghost buttons (Caption / Add caption / Copy md / Remove) that wrap unevenly, so cells have ragged heights and the column is very long (6 small assets fill a laptop screen).
- A click on a non-image **downloads** it in a new tab (`:197-205`). There is no preview of HTML, SVG, markdown, mermaid, JSON or text.
- Copy md always emits image syntax `![…](assets/f)` (`:73-74`), wrong for non-images.
- Upload: one global `Uploading…` label on the button, no per-file progress, no cancel; errors are only a toast (`:77-90`). No client-side size check, so a 40 MiB file is sent and then rejected by the 16 MiB body cap.
- Paste is a window-level handler in Detail (`Detail.svelte:171-188`, `:1060`): it names every unnamed clipboard file `.png` whatever its type, and it fires even while focus is in a markdown editor (the comment at `:169` says "pane is not dirty"; the code doesn't check).
- No rename, no replace, no versions. Removal is a two-step inline Yes/No.
- No keyboard model beyond Tab through every ghost button; the lightbox is images only (`Lightbox.svelte`).

## Scope

**In:** the panel component (layout, row, empty state, read-only), add by pick/drop/paste with per-file progress and error rows, a name-clash prompt, inline caption edit, rename, replace (new version), remove with undo, copy reference, open in viewer, keyboard model, mobile layout, the panel's slice of the paste handler.

**Out:** the viewer itself (TCK-97s7 `AssetViewer`), media-type detection and `kind` (TCK-4wqq), the server's rename/replace/versions/restore routes and stable reference syntax (TCK-33rh), the editor picker and paste-into-editor insertion (TCK-xfx1), sync/adopt (TCK-8n07).

**Also in (assigned here by the cross-review, because no other ticket owned them):** the UI half of the epic's item 6. That is the versions list and the in-place text editor. The viewer (TCK-97s7) stays read-only and shows these through its `actions` slot.

## Design

### Layout (agreed mockup, 2026-11-23)

Mockup: [sf0w-mockup.html](assets/sf0w-mockup.html). Eleven states: empty, populated mixed kinds, row menu + focus, drop/upload, errors + name clash, caption edit + rename, remove with undo, mobile 390px with bottom sheet, viewer open over an HTML asset (the panel's `actions` in its header), the `AssetVersions` popover, and `AssetTextEditor` with the 412 "changed elsewhere" prompt (Reload / Overwrite / Keep editing).

- **List, not grid.** One 40px row per asset: tile (thumbnail for raster and SVG; tinted kind tile with icon + label otherwise), filename (ellipsis) + `vN` chip from v2 on, caption (or muted "No caption"), meta `Kind · size · age` (age from `updated_at`, 33rh). Hash removed (it is in the versions list).
- Header `Assets <count>` + `Add`. A dashed "Drop, paste or choose" footer under the list; the whole section is the drop target. More than 8 rows collapse behind "Show all N".
- Hover/focus reveals two icon buttons: **Copy reference** and **⋯** (menu: Open, Copy reference, Edit caption, Rename, Replace file…, Edit text… (text kinds only), Versions (n), Download, Remove).
- Row click / Enter calls Detail's `openAsset(aid)` (TCK-97s7), which opens the shared `AssetViewerDialog` with the panel's live rows, so ←/→ step through assets; Esc returns focus to the row. The panel supplies the dialog's `actions` snippet (`AssetActions.svelte`: Copy reference, Edit caption, Replace, Edit text, Versions), so the viewer header repeats the row actions as in mockup state 9.
- Empty: a dashed zone "Drop files here · or choose files, or paste a screenshot", with the accepted kinds and 16 MiB limit. Read-only (TCK-c04z): "No assets"; rows keep Open, Copy reference, Download and Versions only.
- Mobile (<768px, `@media (pointer: coarse)` too): 48px tiles, 40px targets, ⋯ always visible and opening a bottom sheet; Add gains a `Photo` button (`accept="image/*" capture`).
- Kind colours become `--tk-kind-{image,svg,html,markdown,mermaid,json,pdf,text,other}` tokens (named by TCK-4wqq's kind strings) with dark overrides in `design/tokens.css`.

### Components and files

- `spa/src/components/assets/AssetsPanel.svelte` (rewrite; same props `id`, `assets`, `onToast`, `readonly`, plus `code`), `AssetRow.svelte`, `AssetTile.svelte`, `AssetMenu.svelte`, `UploadQueue.svelte`. Old file removed; Detail import (`Detail.svelte:94`) moves.
- `spa/src/lib/assetUpload.svelte.ts`: an upload queue (`$state` list of `{key, file, name, loaded, total, status: queued|uploading|error|done, error?}`), sequential, using `XMLHttpRequest` for `upload.onprogress` and `abort()` (fetch has no upload progress). Client-side pre-check: size > 16 MiB → error row, nothing sent; empty file → error row.
- Kinds: import `kindOf`, `KIND_META` and `isTextKind` from TCK-97s7's `spa/src/lib/assetKind.ts`; this ticket adds no kind helper. Tile colours are CSS only: `var(--tk-kind-<kind>)`.
- Reference text: import `assetReference(row)` from TCK-4wqq's `spa/src/lib/assetRefs.ts` (it returns the server's `row.reference`; image syntax for image/SVG, a link otherwise).
- `AssetVersions.svelte`: a popover (a bottom sheet on mobile) from the menu's *Versions (n)*. It lists `GET …/versions` (n, sha8, size, date, author, the name at the time), newest first, with a `git log -- <path>` hint for the old bytes. There is no restore.
- `AssetTextEditor.svelte`, lazy-loaded: *Edit text* in the menu and the viewer actions, offered when `isTextKind(kind)` and the ticket is not read-only. It is a dialog with a monospace `<textarea>` (no new dependency), loaded with 97s7's `fetchAssetText` (a file over 1 MiB opens read-only with "download to edit"). Save PUTs the UTF-8 bytes with `If-Match`; a 412 offers Reload / Overwrite. Esc with unsaved changes asks first. Mermaid and markdown get a live preview through `AssetViewer` with `view: "rendered"`.
- Paste: `pasteAttach` (`Detail.svelte:171-188`) moves into the panel's queue; it **skips** when the event target is an editable element (input, textarea, contenteditable) so xfx1 can own paste-into-editor; unnamed clipboard files get an extension from `file.type` (`pasted-<stamp>.<ext>`).
- Name clash: before upload, a file whose sanitized name equals a live asset's filename prompts *Replace as vN+1* (→ `PUT …/{aid}` with `If-Match` of that asset's `sha256`) / *Keep both* (→ normal upload, server dedupes `-2`) / *Skip*.
- Remove with undo (q-emmywsy): the row dims, a toast `Removed <name>` with **Undo** (the existing `toast(text, actions)` at `Detail.svelte:344` gains an action) stays 8s; the DELETE is sent when the toast expires, on another removal, or on `pagehide`/route leave (with `keepalive: true`, or the browser drops it). Undo cancels the pending timer. No server change. **Undo does not use TCK-33rh's `asset.restore`:** that op has no CLI or API route (only TCK-8n07's sync resolution emits it, when the bytes are on disk), and a `DELETE` removes the mirror file, so a server-side undo would need the old bytes kept (q-1x44yw9: git history only, plus a local copy on replace).
- Mutations still call `invalidate` for the ticket family; SSE `asset` events refresh as today.

### API used (TCK-33rh's shapes; all under `/api/projects/{CODE}/tasks/{ID}/assets`)

| Action | Call | Notes |
|---|---|---|
| list, add | `GET` / `POST …/assets?filename=` (today) | Add keeps the server's `-2` dedupe (`assets.rs:160`), which *Keep both* relies on |
| caption | `PATCH …/{aid}` `{caption: string \| null}` | `null` clears; an absent key changes nothing (33rh's double option) |
| rename | `PATCH …/{aid}` `{filename}` | 409 `conflict` on a taken name, shown inline under the input |
| replace, text save | `PUT …/{aid}`, raw bytes, `If-Match: "<sha256 the user saw>"` | XHR, so progress shows. 412 `{current_sha256}`: "Changed since you opened it — Replace anyway / Cancel"; *anyway* re-sends with the new sha |
| versions | `GET …/{aid}/versions` | Metadata only: old bytes live in git history (q-1x44yw9) |
| remove | `DELETE …/{aid}` | Sent after the undo window (above) |

`AssetRow` fields read here: `kind`, `reference` (4wqq); `version`, `updated_at`, `former_names` (TCK-5yyv). The client functions go in `spa/src/api/assets.ts` (`assetReplace`, `assetRename`, `assetVersions`; `assetSetCaption` gains the double-option body).

## Contract impact

- SPEC §7 "Assets panel" bullet rewritten (list rows, kinds, progress/error rows, clash prompt, rename/replace, undo, keyboard, mobile); SPEC version bump + CHANGELOG line.
- No CLI, help, markdown-output, schema or event change: no goldens, `MD_FMT_VERSION`, `STORAGE_SCHEMA_VERSION` or `LOG_VERSION` move (those belong to TCK-5yyv, TCK-33rh and TCK-4wqq).
- SPEC §7 also gains the versions list and the text editor.
- New design tokens `--tk-kind-*`. Initial-JS budget (≤ 300 KB gzip) holds; no new dependency.

## Order and contract numbers

Done: TCK-payc, TCK-4wqq, TCK-5kha, TCK-97s7. What is left: TCK-rcvp → TCK-5yyv → TCK-33rh, then TCK-8n07 in parallel with TCK-sf0w → TCK-xfx1. TCK-rcvp goes first because log lines are never rewritten, so the new asset log should name agents correctly from its first line.

Every ticket takes **the next free number at merge**, never one written in a spec. On 2026-11-23 they were SPEC 0.9.41, `MD_FMT_VERSION` 18 and `STORAGE_SCHEMA_VERSION` 21. This ticket moves only the SPEC version.

## Acceptance criteria

1. Each asset is one row with tile/thumbnail, filename, version chip (≥ v2), caption, kind · size · age; no sha in the row.
2. Pick, drop and paste each add files; each file shows a pending row with progress and can be cancelled; an oversize file errors without a request; a server error leaves a row with Retry/Dismiss.
3. Paste inside an input/textarea/contenteditable does not upload through the panel.
4. A name clash offers Replace / Keep both / Skip.
5. Caption: click → input, Enter saves, Esc cancels, empty clears to null.
6. Rename keeps the extension, shows a server conflict inline, and the row updates.
7. Replace uploads a new version; the chip increments.
8. Remove hides the row with an 8s Undo toast; Undo restores without a server write; otherwise one DELETE is sent.
9. Row click / Enter opens `AssetViewerDialog` on that asset; ←/→ navigate; Esc returns focus to the row.
10. *Versions (n)* lists every version (33rh's `GET …/versions`). A text asset opens in the editor; Save makes a new version; a stale save gets the 412 prompt and writes nothing unless *Overwrite*.
11. Keyboard: one Tab stop for the list, ↑/↓, Enter, `c`, F2, `.`, Delete; menu is `role="menu"` with arrow keys; shortcuts never fire inside an input and don't trigger Detail's global keys.
12. Read-only ticket: no add, drop, paste, caption, rename, replace or remove.
13. At 390px and in the peek drawer: no horizontal scroll, ≥ 40px targets, bottom-sheet menu. Light and dark both legible (kind tokens ≥ 3:1 on surface).

## Test plan

- Vitest `spa/tests/assetsPanel.test.ts` rewritten: rows per kind, empty/read-only, caption/rename flows, clash prompt, undo timer (fake timers), keyboard map; new `spa/tests/assetUpload.test.ts` for the queue (progress, abort, oversize, retry, PUT with `If-Match` and the 412 path) with a mocked XHR; new `spa/tests/assetTextEditor.test.ts` (load, save, 412, unsaved-close prompt, read-only above 1 MiB).
- Playwright `spa/e2e/assets.spec.ts` updated: pick, drop (DataTransfer), paste (and paste-in-editor skip), progress row, error row, remove + undo, remove + expiry, open viewer and Esc, mobile project at 390px (`mobile.spec.ts`), `deleted.spec.ts` read-only, rename (conflict inline, old reference still renders), replace (chip increments), versions list, and a text edit that saves a new version (33rh merges first).
- `tests/server` needs nothing new from this ticket (routes are 33rh's).

## Gates

`just check`; `cargo test --features embeddings`; `just e2e` (SPA touched). One commit `feat(TCK-sf0w): …`.

## Risks and open points

- **Undo** (q-emmywsy). Deferred delete means a tab killed during the 8s keeps the asset: a safe failure.
- **Blockers:** TCK-33rh (routes and `AssetRow` fields above) and TCK-97s7 (`AssetViewerDialog` props, `assetKind.ts`, `fetchAssetText`) both merge first, so there is no fallback path.
- **SVG thumbnails** are a plain `<img>` of the byte route: TCK-4wqq serves SVG inline as `image/svg+xml` (today it is forced to attachment, `server/api.rs:2038-2047`). SVG as an image never runs script.
- Thumbnail of a large image loads the full bytes; acceptable at the 16 MiB cap, revisit if lists grow.

> File and line references date from 2026-11-16 unless they say otherwise; find the symbol, not the line.
