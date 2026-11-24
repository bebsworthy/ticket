---
id: TCK-4wqq

title: 'Asset media types — detect, store, serve and reference by kind'

status: done
closed: 2026-11-16T21:13:32Z
status_changed: 2026-11-16T21:13:32Z

theme: core

release:

created: 2026-11-16T18:51:44Z

blocks: [TCK-33rh, TCK-5kha, TCK-5yyv, TCK-97s7]

related: [TCK-a077]

parent: TCK-2fpe

rank:
---

# Description

## From the user

Epic TCK-2fpe, scope item 1 (2026-11-14):

> 1. **Types.** Detect and store real media types: images, SVG, HTML, markdown, JSON, mermaid (`.mmd`), PDF, text. Today `.html` lands as `application/octet-stream`.

Moved here from TCK-5kha's "Gaps found attaching the first one (2026-11-14)":

> - `.html` was stored as `application/octet-stream`; detect common text types (html, svg, md, json, mermaid `.mmd`).
> - The printed `reference:` is always image syntax `![…](…)`; for non-images it should be a link `[…](…)`.
> - The web UI should preview artifacts: images inline (exists), HTML in a sandboxed iframe (no scripts, no same-origin), SVG as `<img>`, mermaid via TCK-hg07, others as download.

The third gap's previews belong to **TCK-97s7**. This ticket supplies only the serving headers those previews rely on.

## Problem

`assets::sniff_mime` (`crates/ticket/src/assets.rs:438`) checks magic bytes only. It recognizes png/jpeg/gif/webp/pdf and labels everything else `application/octet-stream`, so HTML, SVG, markdown, mermaid, JSON and text all lose their type. The byte route (`server/api.rs:1954` `inline_eligible`, `:2038–2063`) then serves all of those as an attachment, so nothing can preview them. `asset add` always prints `![…](assets/…)` (`assets.rs:226`), and the SPA copies that same string (`spa/src/components/AssetsPanel.svelte:72`). Image syntax pointing at an HTML file renders as a broken image. No output says what *kind* of thing an asset is, so every consumer re-derives it from the mime (`AssetsPanel.svelte:44–69`).

## Scope

**In:** detection (filename + bytes), the `AssetKind` taxonomy, healing existing rows, per-kind serving headers (CSP sandbox included), the per-kind reference string, and `kind` + `reference` on every asset output (CLI markdown, `--json`, API, SPA types).

**Out:** viewers and previews (TCK-97s7), the panel (TCK-sf0w), editor picker and inline embeds (TCK-xfx1), rename/replace and stable references (TCK-33rh), a CSP for the SPA itself, and new raster formats (avif/bmp/ico stay `other`).

## Design

### Taxonomy: `AssetKind` (new, `crates/ticket/src/model/mod.rs`, beside `Asset`)

`enum AssetKind { Image, Svg, Html, Markdown, Mermaid, Json, Pdf, Text, Other }`, serde `lowercase`. These wire strings are a contract: `image svg html markdown mermaid json pdf text other`.

Each kind has one canonical **stored** mime (no parameters):

| kind | stored `mime` |
|---|---|
| image | `image/png` · `image/jpeg` · `image/gif` · `image/webp` |
| svg | `image/svg+xml` |
| html | `text/html` |
| markdown | `text/markdown` |
| mermaid | `text/vnd.mermaid` |
| json | `application/json` |
| pdf | `application/pdf` |
| text | `text/plain` |
| other | `application/octet-stream` |

`AssetKind::from_mime(&str)` is total: an unknown mime, such as one written by a newer binary, maps to `Other`. `AssetKind::is_text()` is true for `Svg | Html | Markdown | Mermaid | Json | Text`; it is the one "text asset" predicate, used by TCK-33rh (where the UI offers in-place editing) and TCK-8n07 (the conflict-marker guard). The mime column stays the stored truth and **kind is derived, never stored**. There is no column, so `STORAGE_SCHEMA_VERSION` does not move. `Asset` gains `kind: AssetKind` and `reference: String`, both filled in the row mapper (`store/assets.rs:405–418`), so every reader and serializer carries them. `AssetKind::embeds_as_image()` is true for `Image | Svg`.

### Detection: `assets::detect_mime(filename: &str, bytes: &[u8]) -> &'static str`

This replaces `sniff_mime`. The precedence is **magic bytes > extension > content sniff**:

1. **Binary magic wins.** png/jpeg/gif/webp/pdf signatures (today's checks) return their mime whatever the name says. For example, `shot.html` holding PNG bytes is `image/png`.
2. **Not text → other.** Bytes are text when they are valid UTF-8 (a leading BOM is allowed) and contain no NUL. Anything else is `application/octet-stream`. Two cases follow from this. A `.png`/`.jpg`/`.gif`/`.webp`/`.pdf` name whose magic failed is also `other`: the name claims a binary format and the bytes disagree. A `.svg` holding gzip bytes (svgz) is `other`.
3. **Text with a known extension** (last extension, ASCII case-insensitive) decides the kind:
   - `svg` → svg
   - `html` `htm` → html
   - `md` `markdown` → markdown
   - `mmd` `mermaid` → mermaid
   - `json` → json. The bytes are not validated: the viewer reports a parse error.
   - `txt text log csv tsv yaml yml toml ini xml diff patch` → text
4. **Text with no known extension.** This covers stdin's default `attachment.bin`, extensionless names and source files. A content sniff runs on the first 1 KiB after the BOM and leading whitespace:
   - `<svg`, or `<?xml` followed by `<svg` within the window → svg
   - case-insensitive `<!doctype html` or `<html` → html
   - otherwise text. JSON is never sniffed, because `{` starts too many things.

The extension never overrides contrary magic, and a sniff never overrides a known extension. For example, `notes.md` holding `<!doctype html>` stays markdown. All three call sites switch to the new function: add (`assets.rs:121`), reconcile adoption and byte drift (`mirror/assets.rs:107,209`), and the sync keep-file path (`sync/resolve.rs:294`), each passing the row's or file's name. `questions/images.rs:377` also switches, and its "not a raster image" warning fires on `!kind.embeds_as_image()`. SVG then embeds without a warning.

SPEC §4.6 says "never a client-claimed value". That still holds in substance: no type header is ever trusted. The filename's extension becomes an input, but it can never turn binary magic into a different type.

### Backfill: the reconcile "type refresh" (no migration)

The reconcile already reads and hashes every live asset's bytes on every pass (`mirror/assets.rs:95–120`). It gains one branch. On a **clean** row (hash matches) where `detect_mime(row.filename, bytes) != row.mime`, it calls a new `Store::refresh_asset_mime(asset_id, mime)`. This is bookkeeping: it does not bump `modified_at` and it reindexes nothing (mime is not in FTS). The pass records it as an import note, `asset a-000003 type: application/octet-stream → text/html`.

`ticket sync` therefore heals every existing row once, and any mutation's pre-write pass heals that ticket. The same rule covers future detector changes. An older binary only rewrites mime on byte drift, so the two cannot ping-pong. A SQL migration was rejected because it cannot see the bytes, so it could not check for UTF-8. The CHANGELOG tells users to run `ticket sync` once after upgrading.

### Serving: the byte route `GET /api/projects/{CODE}/tasks/{id}/assets/{aid}` (`server/api.rs:1961`)

`inline_eligible` is removed, and one function, `asset_response_headers(kind, mime, filename, download: bool)`, sets the headers.

Every 200 response carries:
- `X-Content-Type-Options: nosniff`
- `Cache-Control: no-store`
- `ETag`
- `Referrer-Policy: no-referrer`
- `Cross-Origin-Resource-Policy: same-origin`

The 304 response stays as it is.

| kind | `Content-Type` | Disposition | `Content-Security-Policy` |
|---|---|---|---|
| image | stored mime | inline | `sandbox; default-src 'none'` |
| svg | `image/svg+xml` | inline | `sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; frame-ancestors 'self'` (**the agreed policy string**, byte-exact) |
| html | `text/html; charset=utf-8` | inline | the same policy string |
| markdown, mermaid, json, text | `text/plain; charset=utf-8` | inline | the same policy string |
| pdf | `application/pdf` | inline | `frame-ancestors 'self'` (no `sandbox`: Chromium refuses to render a PDF in a sandboxed document) |
| other | `application/octet-stream` | attachment | `sandbox; default-src 'none'` |

`sandbox` without `allow-scripts` and without `allow-same-origin` means scripts never run and the document gets an opaque origin, even when someone opens the URL directly in a tab. That is the user's "no scripts, no same-origin", enforced by the server. TCK-97s7's `<iframe sandbox>` adds a second layer on top. Remote loads are blocked (`default-src 'none'`), which matches the click-to-load rule for remote images (q-k3mxsf6). **q-9tnevh7** on this ticket decides remote loads for HTML and SVG; it is the deciding question, because this ticket owns the policy strings. q-xe88nre on TCK-97s7 asks the same thing and is a duplicate. The SPA uses these headers as they are: TCK-97s7's iframe and `<img>` previews, TCK-sf0w's SVG thumbnails as `<img>` (a CSP header on an image load is inert, and SVG-as-image never runs script), and TCK-33rh's by-name route, which calls `asset_response_headers` unchanged. All text-like kinds, JSON included, are served as `text/plain` so a browser displays them instead of downloading them or opening a privileged JSON viewer; the SPA fetches and renders them itself. The policy strings are constants (`ASSET_CSP_DOCUMENT`, `ASSET_CSP_INERT`, `ASSET_CSP_PDF` in `server/api.rs`) that TCK-97s7 and the tests assert byte-for-byte.

`?download=1` forces `Content-Disposition: attachment` for any kind; the viewers use it for their Download button. The disposition gains `filename*=UTF-8''<pct-encoded>` after the quote-stripped ASCII `filename=`.

### Reference: `assets::asset_reference(&Asset) -> String` (one core)

- The label is the caption, or the filename when there is none. Newlines collapse to spaces, and `\`, `[` and `]` are backslash-escaped.
- The destination is `assets/<file>`, where `<file>` is the filename with exactly these characters percent-encoded (uppercase hex): space → `%20`, `(` `%28`, `)` `%29`, `<` `%3C`, `>` `%3E`, `%` `%25`, `#` `%23`, `?` `%3F`. Everything else, non-ASCII included, stays literal. Today those references are broken; the SPA renderer already decodes (`spa/src/lib/markdown/render.ts`, `safeDecode`).
- `image` and `svg` → `![label](dest)`. Every other kind → `[label](dest)`. Mermaid is a link too: inline diagram embedding is TCK-xfx1's job.

`asset add` (`assets.rs:226`) prints it. Its JSON keeps `reference`, and the same string now also rides `asset.reference`. This ticket creates `spa/src/lib/assetRefs.ts` and owns its `assetReference(row): string`, which returns `row.reference`. The server is the single source; the SPA is embedded in the same binary, so there is no older-server fallback. The panel's copy-markdown (`AssetsPanel.svelte:72`) switches to it here; TCK-sf0w and TCK-xfx1 import it, and xfx1 adds a label-override builder to the same module. **Byte parity** is pinned by a shared fixture, `spa/tests/fixtures/asset-refs.json` (`[{filename, caption, kind, reference}]`, covering both syntaxes, every encoded character, escapes, newlines and non-ASCII). This ticket adds the file and a Rust test that reads it (`include_str!` from `tests/engine/assets.rs`); TCK-xfx1's vitest reads the same file. TCK-33rh keeps this syntax (q-zs4442w default). If that question picks an id-carrying form instead, only `asset_reference` and the fixture change.

### Output

- `asset add` line: `asset a-000003 · mockup.html · html · text/html · 12.4 KiB · sha 1a2b3c4d`, then `→ <path>` and `reference: [label](assets/mockup.html)`.
- `asset list` table (`render/mod.rs:384`): `| ID | File | Kind | Type | Size | Caption |`.
- `## Assets` show section (`render/mod.rs:363`): `- a-000001 · overflow-shot.png · image · image/png · 20 B · sha ffa7e9ac`.
- JSON, API, the task payload and the upload response's `data.asset`: every asset object (`AssetRow`) gains `"kind"` and `"reference"`; the upload response's top-level `reference` stays. `spa/src/api/types.ts:430` `AssetRow` gains `kind: AssetKind` and `reference: string`, both required. This ticket owns the exported TS `AssetKind` type there (a string-literal union of the nine); TCK-97s7's `lib/assetKind.ts` imports it. `AssetsPanel`'s `INLINE` set is replaced by `kind`.
- The `--caption` help changes to "Alt/caption text (searchable; the reference's label)".

## Contract impact

- **SPEC:** §4.6, mime bullet rewritten as detection, taxonomy and the type refresh. §5.2.1, the asset paragraph gains the type refresh. §7, the Assets bullet gets the header table, `?download=1` and `kind`/`reference`. Version bump and CHANGELOG line, including "run `ticket sync` once".
- **Goldens:** `show-assets.md` and `help-tree.txt` move, plus a new `asset-list.md`. `MD_FMT_VERSION` takes the next free value at merge (expected 16).
- **Unchanged:** no storage migration, no discussion event, the cli_tree shape (the help text changes only), and SSE.

## Order and contract numbers

Family merge order, with blockers in brackets: 1 TCK-payc → 2 TCK-4wqq → 3 TCK-5kha [4wqq] → 4 TCK-33rh [4wqq] → 5 TCK-97s7 [4wqq] → 6 TCK-8n07 [payc, 33rh] → 7 TCK-sf0w [33rh, 97s7] → 8 TCK-xfx1 [33rh, 97s7, sf0w]. 97s7 may run in parallel with 5kha and 33rh, and 8n07 in parallel with 97s7 and sf0w.

Every ticket takes **the next free number at merge**, never one written in a spec: the SPEC version (0.9.25 today), `MD_FMT_VERSION` (15 today, `render/mod.rs:200`) and `STORAGE_SCHEMA_VERSION` (21 today, `consts.rs:41`). This ticket moves the SPEC version and `MD_FMT_VERSION` (expected 0.9.27 and 16). The asset ids shown above are today's counter form; nothing here parses or assumes the id shape, so TCK-33rh's `a-xxxxxxx` hash ids need no change here.

## Acceptance criteria

1. Each of `x.png x.svg x.html x.md x.mmd x.json x.pdf x.txt x.bin(binary)` adds with the table's mime and kind. A PNG named `x.html` is `image`. A `.svg` that is not UTF-8 is `other`. Stdin with an `<!doctype html>` body is `html`.
2. A pre-existing `application/octet-stream` `.html` row reads `text/html` after `ticket sync`, its `modified_at` is unchanged, and the sync prints a note.
3. The byte route returns exactly the table's headers per kind, policy strings byte-exact. `?download=1` returns attachment. HTML served directly has a CSP `sandbox` with no `allow-scripts`.
4. `asset add mock.html` prints `reference: [mock.html](assets/mock.html)`; `my shot (2).png` gives `![my shot (2).png](assets/my%20shot%20%282%29.png)`. Every row of `spa/tests/fixtures/asset-refs.json` matches `asset_reference`.
5. `kind` and `reference` are present in `asset list --json`, `GET …/assets` and the task payload.

## Test plan

- `tests/engine/assets.rs`: a `detect_mime` matrix covering magic over extension, non-UTF-8, the sniff window and BOM handling; `asset_reference` against the shared fixture `spa/tests/fixtures/asset-refs.json`; the type refresh (adopt, clean refresh, no `modified_at` bump). Replace the `sniff_mime` assertions at `:159–161`.
- `tests/server/parity.rs:853–925`: one upload-and-GET per kind asserting every header, plus `?download=1`. The SVG test flips from octet-stream to sandboxed `image/svg+xml`.
- `tests/cli/task.rs`: add output and list table. `tests/contract/render_golden.rs`: the goldens.
- `tests/crash`: unchanged. The refresh is idempotent; check `kill_points.rs` still passes.
- vitest: the existing `spa/tests/assetsPanel.test.ts` copy case now expects `row.reference` (a link for a non-image).
- Playwright: `e2e/assets.spec.ts` Copy md for an `.html` asset gives link syntax. TCK-97s7 owns the preview e2e.

## Gates

`just check` · `cargo test --features embeddings` · `scripts/check-goldens.sh` (goldens + `MD_FMT_VERSION` in one diff) · the perf leg (`cargo test --release --test perf perf_ -- --ignored --test-threads=1`: the reconcile is the sync hot path) · `scripts/e2e-loop.sh` (the reconcile changes) · `just e2e` (the AssetsPanel switches to `kind`/`reference`). One commit: `feat(TCK-4wqq): asset media types — detect, store, serve and reference by kind`.

## Risks and open points

- **Remote loads in sandboxed HTML/SVG** (q-9tnevh7). These are blocked by default. A mockup that pulls a CDN stylesheet or web font renders unstyled. The default above stands until the question is answered.
- The extension list is a judgment call. Adding to it later is a detector change, and the type refresh heals existing rows when that happens.
- Changing the `Type` column breaks scripts that parse the markdown table. `--json` is the parse contract, so this is acceptable.
- TCK-33rh (rename) must re-run `detect_mime` when an extension changes. TCK-8n07's adopt path inherits detection through the reconcile.
