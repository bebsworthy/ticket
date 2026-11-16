---
id: TCK-hg07

title: Mermaid and images in every markdown surface

status: done
closed: 2026-11-16T15:25:56Z
status_changed: 2026-11-16T15:25:56Z

theme: web-ui

release:

created: 2026-11-14T18:43:50Z

blocks: [TCK-7v8m]

related: [TCK-2fpe, TCK-5kha, TCK-se8x]

parent: TCK-1hys

rank:
---

# Description

## Decision (epic TCK-1hys, 2026-11-14 — settled)
Markdown, mermaid and images render everywhere markdown renders (descriptions, specs, comments, questions: text, context, option bodies). Local image paths upload as assets — that part is TCK-vhsa.

## Decisions (human, 2026-11-16 — settled)
- **q-k3mxsf6 (remote images):** approved suggestion 1, click-to-load: a placeholder shows the host, one click loads the image, and it is always fetched with no Referer.
- **q-j35ezhk (mermaid size):** the human answered "why are we committing the dist ?", then decided in chat to stop committing `crates/ticket/spa/dist/` (TCK-n1kg). Consequence for this ticket: ship the **full mermaid package as lazy chunks**, so every diagram type works. With the dist no longer in git there is no repo growth or upgrade churn. The remaining cost is about 5 MB in the release binary, which is accepted.
- **Blocked by TCK-n1kg.** The mermaid chunks must never be committed, so n1kg lands first.

## Problem
The SPA renderer (`spa/src/lib/markdown/render.ts`, `renderDocument`, by-construction DOM, no innerHTML) shows ```` ```mermaid ```` as a plain code block (`render.ts:254-264`). Images have five gaps:
- Only the read-mode description/spec (`Detail.svelte:1420-1431`, map built at `:158`) gets `assetUrls`. The editor preview `CommentableDoc` (`Detail.svelte:1453`), the comment bodies (`Detail.svelte:1526`, `CommentableDoc.svelte:587`), the detail Q&A (`Detail.svelte:1579/1594`) and the inbox (`Questions.svelte:396/415`) render `![](assets/x.png)` as a broken relative `<img>`.
- No image CSS: images are not sized to the column and cannot be opened full size.
- http(s) image URLs load automatically (`safeUrl`, `render.ts:47`). No CSP exists (`server/` sets none) and `index.html` sets no referrer policy, so a remote image in a pulled ticket sends the viewer's IP, the time and `Referer: http://127.0.0.1:7878/<CODE>/<ID>` to a third party.
- SVG assets are served as `application/octet-stream` + `attachment` + `nosniff` (`server/api.rs:1777-1885`), so `![](assets/x.svg)` cannot display. That fix belongs to TCK-2fpe.

## Scope
**In:** mermaid fences in every markdown surface, lazy-loaded. Asset images resolve on every surface. Images get column sizing and click-to-open. A remote-image privacy policy. The bundle gate and the build changes that code-splitting needs. Light/dark diagram themes.
**Out:** SVG/`.mmd`/HTML asset types and previews, and the asset panel (TCK-2fpe). Local-path image upload (TCK-vhsa). Alerts, `<details>` and task lists (TCK-se8x). A CSP header (follow-up: mermaid's render injects `<style>`, so it needs separate design). The CLI, the mirror, markdown output.

## Design
**Renderer stays synchronous; diagrams are a post-render pass.**
- `render.ts` keeps emitting `<pre><code class="language-mermaid">` with its tracked leaf. Leaf consumption and comment anchoring do not change, and comments anchored inside the source still work.
- New `spa/src/lib/markdown/mermaid.ts`: `hydrateDiagrams(root, { scheme, signal }): Promise<string[]>` (returns warnings).
  - It finds `pre > code.language-mermaid`. A memoized `import("mermaid")` runs only when one exists.
  - `initialize({ startOnLoad: false, securityLevel: "strict", theme: scheme === "dark" ? "dark" : "default", htmlLabels: false, flowchart: { htmlLabels: false }, suppressErrorRendering: true, fontFamily: <--tk-font stack> })`.
  - `htmlLabels: false` keeps labels as SVG `<text>`. `foreignObject` HTML inside an `<img>` measures and renders unreliably.
  - Renders are queued one at a time (mermaid is not re-entrant) and abort on `signal`.
  - An LRU cache (64 entries) keyed `scheme + "\0" + source` holds the SVG string or the error.
- On success, a `<figure class="md-diagram" data-testid="md-diagram">` goes in before the `<pre>`. It holds `<img alt="diagram" src="data:image/svg+xml;charset=utf-8,…">` (never injected markup). The `<pre>` gets `md-diagram-source` and collapses. A text-free toggle button (aria-label "Show diagram source"; label drawn by CSS, so no untracked text) reveals it.
- On a render error, the source stays visible and a warning `mermaid: <message>` joins the component's `md-warnings`. If the lazy import fails (a stale cached `/` after a rebuild, see docs/build.md "Known caching seam"), the source stays visible with the warning "diagram renderer failed to load — reload the page".
- Callers:
  - `MarkdownView` runs the pass after `replaceChildren` (`MarkdownView.svelte:34`).
  - `CommentableDoc` runs it after `applyOverlays` (`CommentableDoc.svelte:99-105`). The pass inserts no text nodes, so the leaf map stays valid. That effect re-runs on every comment change, which is why the cache exists.
  - Both effects read `theme.applied` (`lib/theme.svelte.ts`), so a theme switch re-hydrates from the cache or with one new render.
- Security, in layers: our code never assigns innerHTML. mermaid sanitizes labels with its bundled DOMPurify 3.4.x under `strict`. SVG shown in an `<img>` cannot run script or load anything. DOMPurify lives only inside the lazy chunk; it is not our renderer's sanitizer (ADR 0001 ruling stands). The `innerHTML` source-scan (`tests/markdown.test.ts:60`) keeps covering `src/`.

**Images** (`render.ts:190-212`):
- Every `<img>` gets `class="md-img"`, `loading="lazy"`, `decoding="async"` and `referrerPolicy="no-referrer"`. CSS adds `max-width: 100%; height: auto` in both hosts' styles.
- A delegated click on `img.md-img` or `.md-diagram img` opens the lightbox. Extract it from `AssetsPanel.svelte` into a shared component.
- Remote (absolute http/https) images follow the recommended default (see question): click-to-load. They render as `<button class="md-remote-img" data-host="<host>">`, labelled by CSS `attr(data-host)` with no text node. Click swaps in the `<img>`. Relative and asset images load as today.

**Asset map on every surface:**
- Extract `assetUrlMap(ticketId, projectCode, assets)` from `Detail.svelte:158`.
- Pass it to the editor-preview `CommentableDoc`, both comment `MarkdownView`s, and the detail Q&A text/suggestions, plus TCK-97av's context and option bodies.
- The inbox has no asset list per row. Add `useTicketAssets(id)` (project-keyed query, `projectKey`). Fetch it only for rows whose markdown contains `assets/`.

**Bundle gate and build:**
- `scripts/check-bundle-budget.mjs` sums every `assets/*.js` today (its header says it assumes no dynamic imports). Rewrite it so "initial" means the entry named in `index.html` plus its static imports, followed transitively. Lazy chunks are reported separately. A total-JS ceiling (2 MB gzip) catches accidental growth. The gate fails if any `mermaid` chunk is initial.
- `vite.config.ts` `hexAssetNames()` renames files after the write. That breaks the `import("./mermaid.core-….js")` references inside chunks.
  - Replace it with rollup `output.hashCharacters: "hex"`: re-test it, since the logged css-post bug was on an earlier 7.3.x and the tree has 7.3.8.
  - Fallback if that bug remains: `server/assets.rs:109 cache_control_for` marks every `assets/` path immutable (vite writes only content-hashed files there), and the `hash_heuristic` test (`:150`) changes with it.
- Determinism: TCK-n1kg replaces the old "committed dist matches the fresh build" gate with a CI check that builds twice and diffs. The lazy chunks must pass it. The dist is gitignored after n1kg, so `git status` no longer proves anything.
- The `hexAssetNames()` rationale still holds without a committed dist. Hex names are what earn the `immutable` Cache-Control (`assets.rs` `looks_like_hash`), and that applies to every lazy chunk too.

## Measured (probe, mermaid 12.3.0 + vite 7, lazy import)
- Current initial JS: one entry, 540,853 B raw / 166 KB gzip.
- mermaid: 57 lazy chunks, 5.2 MB raw / 1.5 MB gzip in total. The core chunk is 163 KB gzip; flowchart is about 21 KB plus dagre.
- The largest chunks are only fetched when a diagram needs them: elk 460 KB gzip, cytoscape 143 KB, cynefin 138 KB, katex 77 KB.
- The initial budget is untouched. The built dist grows from 628 KB to about 5.8 MB. It is a gitignored build artifact after TCK-n1kg, so there is no git churn. The release binary (40 MB) grows by about 5 MB, which is accepted (q-j35ezhk).

## Contract impact
- SPEC §7: a new "Markdown rendering" bullet (mermaid, image sizing, lightbox, remote policy, asset resolution on every surface). Amend the assets-panel text "No new front-end dependency" (SPEC.md:687).
- A SPEC version entry and a CHANGELOG line.
- docs/build.md: lazy chunks, the new gate, the caching seam now also hitting lazy imports. Write on top of TCK-n1kg's rewrite of that file; it no longer describes a committed dist.
- No CLI, help, golden, `MD_FMT_VERSION`, storage schema or cli_tree change.

## Acceptance criteria
1. A mermaid fence renders as a diagram in the description, spec, editor preview, comments, question text and TCK-97av context/option bodies.
2. A page with no fence requests no mermaid chunk.
3. Invalid mermaid shows its source plus a warning, never a blank.
4. Switching the theme re-themes diagrams without a reload.
5. `assets/<name>` images resolve on every surface above and in the inbox.
6. Images fit the column; clicking one opens the lightbox.
7. A remote image makes no network request until the user clicks it, and is fetched with no referrer.
8. The initial JS stays ≤ 300 KB gzip, and the gate counts initial chunks only.
9. Two consecutive SPA builds are byte-identical (TCK-n1kg's CI diff check), lazy chunks included.

## Test plan
- **vitest:**
  - A mermaid fence keeps its tracked leaf and selection mapping.
  - Image attributes, the remote placeholder, asset maps on comment and question surfaces.
  - `hydrateDiagrams` with `vi.mock("mermaid")`: success, error, cache hit, abort on unmount, theme change.
  - The source-scan ban still passes.
- **Playwright** (new `e2e/markdown.spec.ts`, fixture world):
  - Diagram `img` loads (naturalWidth > 0).
  - No `mermaid` request on a page without a fence (`page.on("request")`).
  - Error path.
  - Dark toggle.
  - A comment anchored inside a fence.
  - An asset image in a comment and in a question.
  - A remote image intercepted with `page.route`: no request before the click.
  - Lightbox.
  - Mobile project: no horizontal scroll.
  - Add a diagram case to `embedded.spec.ts` (`just e2e-release`) so lazy chunks are served from the embed.

## Gates
`just check` (incl. SPA gates, run after TCK-n1kg so `check-spa` builds first). `cargo test --features embeddings`. Playwright green. `just e2e-release` for the embedded leg. A Rust test if the `assets.rs` fallback is taken.

## Risks / open points
- Remote-image policy and the size cost are decided (see Decisions). Nothing is open.
- Mermaid's XSS history is mitigated by `strict` plus `<img>`.
- Many diagrams on one page render one at a time; the cache helps.
- In the editor preview, live re-render while typing should be debounced (300 ms).
- Ordering: TCK-se8x touches `render.ts` too, so land this first and let se8x reuse the post-render pass pattern. TCK-2fpe reuses `hydrateDiagrams` for `.mmd` previews.
