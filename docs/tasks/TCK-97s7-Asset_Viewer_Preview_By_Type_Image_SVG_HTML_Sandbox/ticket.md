---
id: TCK-97s7

title: 'Asset viewer — preview by type (image, SVG, HTML sandbox, markdown, mermaid, PDF, text)'

status: done
closed: 2026-11-16T23:32:10Z
status_changed: 2026-11-16T23:32:10Z

theme: web-ui

release:

created: 2026-11-16T18:51:44Z

blocks: [TCK-sf0w, TCK-xfx1]

related: [TCK-a077]

parent: TCK-2fpe

rank:
---

# Description

## From the user (epic TCK-2fpe, 2026-11-14)

> 3. **Display.** Preview by type: images inline + lightbox; SVG as `<img>`; HTML in a sandboxed iframe (no scripts, no same-origin); markdown rendered; mermaid via TCK-hg07; PDF/text viewers; everything else a download.

## Problem

Only raster images and PDF can be looked at today. `AssetsPanel.svelte:45-51` hard-codes the inline allowlist (png/jpeg/gif/webp/pdf). Images open the shared `Lightbox`. Every other asset is a download link (`AssetsPanel.svelte:201-211`). PDF is in the allowlist but gets no preview either: it is just a link that opens in a new tab. The server serves everything outside that allowlist as `application/octet-stream` + `attachment` (`server/api.rs:1954-1959`, `:2038-2050`). So an SVG, HTML mockup, `.md`, `.mmd` or JSON asset cannot be seen without downloading it. There is no single place that knows how to show an asset.

## Scope

**In:**
- One reusable viewer that previews any asset by its `kind`.
- A dialog that hosts it, with prev/next across the ticket's assets.
- Size limits for text-like previews.
- The client side of the security model: the iframe sandbox, `referrerpolicy`, and fetch options.
- A minimal AssetsPanel wiring: every row opens the viewer.
- A `?asset=<aid>` deep link on the detail route.
- A Rendered / Source toggle for the text-backed kinds (the mockup's viewer header, TCK-sf0w state 9).

**Out:**
- Server mime/kind detection and the response headers. TCK-4wqq owns them, and this ticket depends on them (contract below).
- The panel redesign (TCK-sf0w).
- Markdown embeds and the editor picker (TCK-xfx1, which reuses this viewer).
- Editing text assets in place: the API is TCK-33rh's, the editor UI TCK-sf0w's. Versions and every mutation (caption, rename, replace, remove) are TCK-sf0w's too; the viewer is read-only and exposes an `actions` slot for them.
- Syntax highlighting, pdf.js, and a site-wide CSP for the SPA (still the hg07 follow-up).

## Design

**Kind.** The SPA reads the required `AssetRow.kind` from TCK-4wqq: `image | svg | html | markdown | mermaid | json | pdf | text | other`. The TS `AssetKind` type lives in `spa/src/api/types.ts` (4wqq's). The SPA ships inside the same binary as the server, so there is no older-server fallback, and the client never sniffs.
- New `spa/src/lib/assetKind.ts` is the **single owner** of the per-kind client helpers. TCK-sf0w and TCK-xfx1 import it and add no kind helper of their own.
  - `kindOf(row): AssetKind` returns `row.kind`.
  - `KIND_META: Record<AssetKind, { label, short, glyph }>`: the label is "HTML", "Markdown" and so on; `short` is the tile text (`MD`, `MMD`, `TXT`, …; `other` shows the upper-cased extension).
  - `isTextKind(kind)` is the twin of 4wqq's `AssetKind::is_text()`.
  - `embedsAsImage(kind)` is true for `image | svg`.

**Components** (`spa/src/components/`):
- `AssetViewer.svelte`: the body only, so it can embed. Props are `{ ticketId: string, asset: AssetRow, assetUrls: Map<string, string>, scheme: "light" | "dark", view?: "rendered" | "source" }`. The byte URL is `assetUrls.get(asset.filename)`, the hg07 map, which TCK-33rh extends to former names. `view: "source"` shows the text-backed kinds (`html`, `svg`, `markdown`, `mermaid`) as code through `fetchAssetText`. It renders by kind:
  - `image`: `<img class="av-img" referrerpolicy="no-referrer">` at fit-to-viewport size. A click toggles 1:1 zoom with scroll.
  - `svg`: `<img>` with the byte URL. It is never inline markup and never an `<object>`, so no script can run.
  - `html`: `<iframe sandbox="" src={bytes} referrerpolicy="no-referrer" loading="lazy" title={filename}>`. The empty `sandbox` means no scripts, no same-origin, no forms, no popups and no top navigation. The iframe is the full dialog body on a white surface (mockups assume a white page).
  - `markdown`: fetches the text, then renders it with `renderDocument(text, document, { assetUrls })` (the existing no-innerHTML renderer) inside a `MarkdownView`. Relative `assets/<file>` references in the document resolve to the same ticket's assets.
  - `mermaid`: fetches the text and renders the diagram with the theme's scheme. Its source is the dialog's Source view (the same toggle as the other text-backed kinds).
  - `json`: fetches the text. When it is within the pretty-print limit and `JSON.parse` succeeds, it shows `JSON.stringify(v, null, 2)`; otherwise the raw text. Either way it is a `<pre><code>` filled through `textContent`.
  - `text`: the same code view, raw.
  - `pdf`: `<iframe src={bytes}>` with no sandbox, because Chrome refuses to run its PDF viewer in a sandboxed frame. It is same-origin, but the browser's PDF viewer does not run document script with the page's origin, and the bytes are served inline today already. On a touch device (`pointer: coarse`) it shows the Open/Download buttons instead, because iOS shows only the first page.
  - `other`, and any failed fetch: a file card (glyph, filename, size, mime) with Download.
- `AssetViewerDialog.svelte`: a bits-ui `Dialog`, the same library as `ShortcutHelp.svelte:14`. It provides focus trap, Esc and restore. **This is the one viewer API**; TCK-sf0w and TCK-xfx1 consume it as is:
  ```ts
  { ticketId: string; assets: AssetRow[];        // the ticket's live assets, in the host's order
    index: number;                                // $bindable: ←/→ move it
    assetUrls: Map<string, string>; scheme: "light" | "dark";
    onClose: () => void;                          // the host restores focus to its opener
    actions?: Snippet<[AssetRow]> }               // extra header buttons (TCK-sf0w's row actions)
  ```
  - Header: filename, caption, kind, human size, "n of N", the Rendered / Source toggle (text-backed kinds only), `Open in new tab`, `Download` (the byte URL with `download=1` added to its query, 4wqq), then the `actions` snippet.
  - ←/→ step through `assets` (wrapping off), outside text inputs.
  - Callers load it with `import()` on first open, so the viewer stays out of the initial chunk. `check-bundle-budget` must still show initial ≤ 300 KB gzip.
- `Lightbox.svelte` stays the overlay for markdown images and diagrams (hg07). The asset panel switches from `Lightbox` to the dialog here; TCK-xfx1 later routes clicks on asset embeds in markdown to the dialog, and non-asset images keep the Lightbox.
- **Host.** Detail owns the one dialog instance (lazy). It opens from `?asset=<aid>`, and `openAsset(aid)` sets that query. Detail passes `openAsset` to the panel (this ticket; TCK-sf0w keeps it) and to its markdown hosts (TCK-xfx1). Surfaces outside Detail (the question page, the inbox) mount their own lazy dialog with the same props; that is TCK-xfx1's.

**Mermaid reuse.** Refactor `lib/markdown/mermaid.ts:230-270`. The per-fence body becomes an exported `renderDiagram(source, { scheme, signal }): Promise<{ svg } | { error }>`, which keeps the queue, the LRU cache and `LOAD_FAILED`. `hydrateDiagrams` then calls it. The viewer and xfx1's `.mmd` embeds call `renderDiagram` and show the result through the existing `placeDiagram`/`sizedSvg` `<img src="data:…">` path. No new mermaid code.

**Fetching text** (new `spa/src/lib/assetText.ts`):
- `fetchAssetText(url, limit, signal)`: `fetch(url, { referrerPolicy: "no-referrer", signal })`, streams through `body.getReader()`, and cancels once `limit` bytes are read.
- It decodes with `TextDecoder("utf-8")`. A NUL byte in the first 8 KiB, or more than 1% U+FFFD, means binary, and the viewer shows the file card.
- It returns `{ text, truncated }`. The byte route sends `Cache-Control: no-store` (`server/api.rs:2033,2057`), so every open refetches; that is acceptable at the limits below.

**Limits** (constants in `assetText.ts`; the per-file cap is 16 MiB):

| kind | fetched | rendered |
|---|---|---|
| text, json | first 1 MiB | as code; a "Showing the first 1 MiB — download for the rest" notice when truncated |
| json pretty-print | — | only when the whole file is ≤ 1 MiB |
| markdown | ≤ 512 KiB | rendered; a larger file shows as text (truncated) |
| mermaid | ≤ 50,000 chars (mermaid's `maxTextSize`) | rendered; a larger file shows its source plus a warning |

**Security, in layers:**
1. Our code never assigns innerHTML. The source-scan ban in `tests/markdown.test.ts` covers the new files.
2. HTML and SVG are only ever shown in a sandboxed iframe or an `<img>`.
3. **Server contract required from TCK-4wqq.** It covers the moment the byte URL is opened top-level (Open in new tab), where our sandbox does not apply. The API is same-origin and has no auth, so a scripted asset running at the app's origin could write tickets. For `html` and `svg`, the server must send:
   - `Content-Type` `text/html; charset=utf-8` or `image/svg+xml`, inline;
   - `Content-Security-Policy: sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; frame-ancestors 'self'`;
   - `Referrer-Policy: no-referrer`;
   - `nosniff`.

   For `markdown`, `mermaid`, `json` and `text`, `text/plain; charset=utf-8` inline with the same CSP is enough.
4. Referrer: every `img`, `iframe` and `fetch` here is no-referrer. A link clicked inside an HTML preview navigates only that frame (no top navigation, no popups). The response's `Referrer-Policy` keeps the outgoing request from leaking.

**Deep link.** On the detail route, `?asset=<aid>` opens the dialog, for example `?asset=a-7k2m9xq` (TCK-33rh's hash ids; the value is matched against `AssetRow.id` as an opaque string, so no id shape is assumed). The router keeps the route object on a query change (`router.svelte.ts:160-165`). Closing and ←/→ replace the query. An unknown id, a pre-33rh legacy id included, is ignored.

**Touch points:**
- `AssetsPanel.svelte:193-211`: every row opens the dialog; thumbnails stay image-only, with a kind glyph otherwise (TCK-4wqq has already replaced the `INLINE` set with `kind`).
- `api/types.ts:430`: nothing; 4wqq adds the required `kind` and `reference`.
- `Detail.svelte:1791`: the dialog host plus the `?asset=` read.

## Contract impact

- SPEC §7:
  - A new **Asset viewer** bullet.
  - Amend the **Assets panel** bullet (it opens the viewer; the lightbox is only for markdown images).
  - Bump the SPEC version and add a CHANGELOG line.
- No CLI, help, golden, `MD_FMT_VERSION`, schema or `LOG_VERSION` change. The headers above are TCK-4wqq's contract change; this ticket only consumes them.

## Order and contract numbers

Family merge order, with blockers in brackets: 1 TCK-payc → 2 TCK-4wqq → 3 TCK-5kha [4wqq] → 4 TCK-33rh [4wqq] → 5 TCK-97s7 [4wqq] → 6 TCK-8n07 [payc, 33rh] → 7 TCK-sf0w [33rh, 97s7] → 8 TCK-xfx1 [33rh, 97s7, sf0w]. 97s7 may run in parallel with 5kha and 33rh, and 8n07 in parallel with 97s7 and sf0w.

Every ticket takes **the next free number at merge**, never one written in a spec: the SPEC version (0.9.25 today), `MD_FMT_VERSION` (15 today, `render/mod.rs:200`) and `STORAGE_SCHEMA_VERSION` (21 today, `consts.rs:41`). This ticket moves only the SPEC version (expected 0.9.30).

## Acceptance criteria

1. Every kind opens in the dialog from the assets panel and previews as the table/design says. `other` offers a download.
2. An HTML asset whose `<script>` POSTs to `/api/projects/{CODE}/tasks/{id}/comments` and sets `top.location` changes nothing, both in the viewer and when opened in a new tab.
3. An SVG with `<script>`/`onload` runs nothing.
4. A 5 MiB text asset transfers about 1 MiB, shows the truncation notice, and stays responsive.
5. Mermaid and markdown previews follow the light/dark switch live.
6. No viewer request sends a `Referer`.
7. Initial JS stays ≤ 300 KB gzip. The dialog is a lazy chunk.
8. ←/→, Esc, focus restore, and `?asset=` all work. On mobile there is no horizontal scroll.

## Test plan

- **vitest** (`spa/tests/`):
  - `assetKind` (`KIND_META` covers all nine kinds; `isTextKind` matches 4wqq's `is_text` list).
  - `fetchAssetText` (truncation, cancel, binary detection, abort) against a mocked stream.
  - `AssetViewer` renders the right element and attributes per kind, including the `sandbox=""` and `referrerpolicy` attributes.
  - The `renderDiagram` refactor keeps every existing `hydrateDiagrams` test green.
  - The innerHTML source scan.
- **Playwright** (new `e2e/asset-viewer.spec.ts`, `useProject` world seeded through `asset add` with each kind):
  - Per-kind preview.
  - The hostile HTML/SVG cases, proven with `trackWrites` + `settle`.
  - Truncation, dark toggle, Rendered / Source, ←/→ with the query following, deep link, Download sends `download=1`, mobile.
  - `page.on("request")` to assert no `referer` header.
- `embedded.spec.ts` (`just e2e-release`): open the viewer, so the lazy chunk is served from the embed.

## Gates

- `just check`.
- `cargo test --features embeddings`.
- `just e2e`, plus `just e2e-release` (new lazy chunk).
- One commit: `feat(TCK-97s7): asset viewer — preview by type`.

## Risks and open points

- **Kind names and headers** come from TCK-4wqq, the blocker, so this ticket does not start before it lands.
- **Relative resources inside an HTML asset** (sibling images, CSS) do not load: the iframe loads the id-addressed byte route, and 4wqq's CSP blocks them anyway. TCK-33rh's `…/assets/by-name/<file>` route gives a natural base URL, but loading siblings would also need a 4wqq policy change (`img-src`/`style-src` for the route). That is not planned in this family.
- **Remote resources** are decided by **q-9tnevh7 on TCK-4wqq**, which owns the CSP. q-xe88nre on this ticket is a duplicate of it. This spec proceeds on the shared default: blocked.
- iOS PDF falls back to buttons. Firefox renders PDFs with pdf.js, whose scripting runs inside its own sandbox (accepted).
- The look of the dialog follows TCK-sf0w's mockup (state 9) once it is approved. The props above are the contract sf0w and xfx1 build on.
