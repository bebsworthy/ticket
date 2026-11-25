<script module lang="ts">
  import { SvelteSet } from "svelte/reactivity";

  /** Asset contents the viewer let load remote content this session. In
   * memory only — a reload asks again, as lib/markdown/render.ts does. */
  const loadedRemote = new SvelteSet<string>();
</script>

<script lang="ts">
  // AssetViewer (TCK-97s7) — the preview BODY for one file, by its
  // server-assigned `kind` (lib/assetKind.ts): a ticket's asset, or a file of
  // the project (TCK-k59a). No chrome: the dialog (AssetViewerDialog), the
  // text editor and the file page host it.
  //
  // Security, client side (the server's per-kind CSP is TCK-4wqq's):
  // - No markup from an asset ever enters our DOM. HTML renders in an
  //   `<iframe sandbox="">` (no scripts, no same-origin, no forms, no
  //   popups, no top navigation); SVG as an `<img>`; markdown through
  //   the by-construction renderer; text and JSON as text nodes.
  // - Nothing remote loads until "Load remote content" (TCK-a077): HTML then
  //   reloads from `?remote=1`, and SVG moves to the same sandboxed iframe.
  //   Always offered: entities, escapes and encodings hide a URL from a scan.
  // - Every img, iframe and fetch here sends no Referer.
  // - PDF is the one unsandboxed frame (Chrome refuses to run its viewer
  //   in a sandboxed one); a touch device gets Open/Download instead
  //   (iOS shows only the first page).
  //
  // Text-backed kinds stream through `fetchAssetText` with the limits in
  // lib/assetText.ts; a failed fetch or binary bytes show the file card.
  // The text editor (TCK-sf0w) passes its unsaved `text` instead: nothing is
  // fetched, HTML goes into the frame as `srcdoc` under the byte route's CSP
  // and SVG into the <img> as a data URL.
  import { MediaQuery } from "svelte/reactivity";
  import { assetDownloadUrl, assetRemoteUrl } from "../api/assets.ts";
  import type { AssetRow } from "../api/types.ts";
  import { hasSourceView, humanSize, KIND_META, kindOf } from "../lib/assetKind.ts";
  import {
    fetchAssetText,
    JSON_PRETTY_LIMIT,
    limitLabel,
    MARKDOWN_LIMIT,
    MERMAID_FETCH_LIMIT,
    MERMAID_MAX_CHARS,
    TEXT_LIMIT,
    type AssetText,
  } from "../lib/assetText.ts";
  import { diagramDataUrl, renderDiagram, type Rendered } from "../lib/markdown/mermaid.ts";
  import AssetIcon from "./assets/AssetIcon.svelte";
  import MarkdownView from "./MarkdownView.svelte";

  let {
    file,
    url,
    contentKey,
    assetUrls,
    scheme,
    view = "rendered",
    text: given,
  }: {
    file: Pick<AssetRow, "filename" | "kind" | "mime" | "size"> & { caption?: string | null };
    /** Its byte route. */
    url: string;
    /** Names this file with these bytes: what "Load remote content" lasts for. */
    contentKey: string;
    /** filename → byte-route URL (lib/assetUrls.ts): markdown previews
     * resolve their `assets/<file>` references through it. */
    assetUrls?: Map<string, string>;
    scheme: "light" | "dark";
    /** `source` shows html/svg/markdown/mermaid as code. */
    view?: "rendered" | "source";
    /** Show this in place of the asset's bytes (an unsaved edit). */
    text?: string;
  } = $props();

  type Mode = "image" | "svg" | "html" | "pdf" | "card" | "markdown" | "mermaid" | "json" | "code";

  const kind = $derived(kindOf(file));
  const downloadHref = $derived(assetDownloadUrl(url));
  const mode: Mode = $derived.by(() => {
    if (view === "source" && hasSourceView(kind)) return "code";
    switch (kind) {
      case "image":
      case "svg":
      case "html":
      case "pdf":
      case "markdown":
      case "mermaid":
      case "json":
        return kind === "markdown" && file.size > MARKDOWN_LIMIT ? "code" : kind;
      case "text":
        return "code";
      default:
        return "card";
    }
  });
  /** The bytes a text-backed mode fetches (0 = no fetch). */
  const fetchLimit = $derived(
    mode === "markdown" ? MARKDOWN_LIMIT : mode === "mermaid" ? MERMAID_FETCH_LIMIT : mode === "json" || mode === "code" ? TEXT_LIMIT : 0,
  );

  type Loaded = { status: "loading" } | { status: "error" } | ({ status: "ok" } & AssetText);
  let loaded = $state<Loaded | null>(null);

  $effect(() => {
    const target = url;
    const limit = fetchLimit;
    if (limit === 0 || given !== undefined) {
      loaded = null;
      return;
    }
    const pass = new AbortController();
    loaded = { status: "loading" };
    fetchAssetText(target, limit, pass.signal).then(
      (result) => {
        if (!pass.signal.aborted) loaded = { status: "ok", ...result };
      },
      () => {
        if (!pass.signal.aborted) loaded = { status: "error" };
      },
    );
    return () => pass.abort();
  });

  const text = $derived(given ?? (loaded?.status === "ok" && !loaded.binary ? loaded.text : null));
  const truncated = $derived(loaded?.status === "ok" && loaded.truncated);
  /** A failed fetch or binary bytes: the file card. */
  const unreadable = $derived(loaded?.status === "error" || (loaded?.status === "ok" && loaded.binary));
  const mermaidTooLong = $derived(mode === "mermaid" && text !== null && (truncated || text.length > MERMAID_MAX_CHARS));

  /** The code view's text: JSON pretty-printed when whole and valid. */
  const codeText = $derived.by(() => {
    if (text === null) return "";
    if (mode !== "json" || truncated || file.size > JSON_PRETTY_LIMIT) return text;
    try {
      return JSON.stringify(JSON.parse(text), null, 2);
    } catch {
      return text;
    }
  });

  let diagram = $state<Rendered | null>(null);
  $effect(() => {
    const source = mode === "mermaid" && !mermaidTooLong ? text : null;
    const wanted = scheme;
    if (source === null) {
      diagram = null;
      return;
    }
    // A theme switch keeps the old diagram up until the new one lands.
    const pass = new AbortController();
    void renderDiagram(source, { scheme: wanted, signal: pass.signal }).then((result) => {
      if (!pass.signal.aborted) diagram = result;
    });
    return () => pass.abort();
  });

  // PDF on a touch device: buttons (jsdom ships no matchMedia).
  const coarseQuery = typeof matchMedia === "function" ? new MediaQuery("(pointer: coarse)", false) : null;
  const coarse = $derived(coarseQuery?.current ?? false);

  // The byte route's CSP for a document (the Rust ASSET_CSP_DOCUMENT; the
  // frame's own `sandbox` covers the rest): no remote loads. Ahead of the
  // text, so nothing in it loads first; the doctype keeps standards mode.
  function previewDocument(source: string): string {
    const csp = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:";
    return `<!doctype html><meta http-equiv="Content-Security-Policy" content="${csp}">${source}`;
  }

  // Remembered per content: a replaced asset asks again.
  /** Never for unsaved text: typing must not send a request. */
  const remote = $derived(given === undefined && loadedRemote.has(contentKey));
  const frameSrc = $derived(given !== undefined ? undefined : remote ? assetRemoteUrl(url) : url);

  let noteEl: HTMLElement | undefined = $state();
  function loadRemote(): void {
    loadedRemote.add(contentKey);
    // The button goes; the focus stays in the dialog, where ←/→ work.
    noteEl?.focus({ preventScroll: true });
  }

  let zoomed = $state(false);
  $effect(() => {
    void url;
    zoomed = false;
  });
</script>

{#snippet card(note?: string)}
  <div class="av-card" data-testid="av-card">
    <span class="av-glyph" aria-hidden="true">{KIND_META[kind].glyph}</span>
    <p class="av-card-name mono">{file.filename}</p>
    <p class="av-card-meta">{humanSize(file.size)} · <span class="mono">{file.mime}</span></p>
    {#if note}<p class="av-card-note">{note}</p>{/if}
    <p class="av-card-actions">
      {#if kind === "pdf"}
        <a class="tk-btn tk-btn-secondary" href={url} target="_blank" rel="noopener noreferrer" referrerpolicy="no-referrer">Open</a>
      {/if}
      <a class="tk-btn tk-btn-primary" href={downloadHref} download={file.filename} referrerpolicy="no-referrer" data-testid="av-card-download">Download</a>
    </p>
  </div>
{/snippet}

{#snippet notice(message: string)}
  <p class="av-notice" data-testid="av-notice">{message}</p>
{/snippet}

<div class="av" data-testid="asset-viewer-body" data-kind={kind} data-mode={mode}>
  {#if mode === "image"}
    <div class="av-scroll" class:zoomed>
      <button
        type="button"
        class="av-zoom"
        aria-label={zoomed ? "Fit to window" : "Show at full size"}
        aria-pressed={zoomed}
        onclick={() => (zoomed = !zoomed)}
      >
        <img class="av-img" class:zoomed src={url} alt={file.caption ?? file.filename} referrerpolicy="no-referrer" />
      </button>
    </div>
  {:else if mode === "html" || mode === "svg"}
    {#if mode === "html" || given === undefined}
      <div class="av-sandbox" data-testid="av-sandbox-note" tabindex="-1" bind:this={noteEl}>
        <AssetIcon name="lock" />
        <span class="av-sandbox-text">
          {#if remote}
            Sandboxed preview — remote styles, fonts and images are on; scripts, forms and same-origin access are off.
          {:else if mode === "svg"}
            Shown as an image — scripts and remote content are off.
          {:else}
            Sandboxed preview — scripts, forms, same-origin access and remote content are off.
          {/if}
        </span>
        {#if given === undefined && !remote}
          <button type="button" class="tk-btn tk-btn-secondary tk-btn-sm" data-testid="av-load-remote" onclick={loadRemote}
            >Load remote content</button
          >
        {/if}
      </div>
    {/if}
    {#if mode === "html" || remote}
      <!-- A new element per URL: a changed src would add a history entry. -->
      {#key frameSrc}
        <iframe
          class="av-frame av-html"
          sandbox=""
          src={frameSrc}
          srcdoc={given === undefined ? undefined : previewDocument(given)}
          referrerpolicy="no-referrer"
          loading="lazy"
          title={file.filename}
        ></iframe>
      {/key}
    {:else}
      <div class="av-scroll av-checker">
        <img class="av-img av-svg" src={given === undefined ? url : diagramDataUrl(given)} alt={file.caption ?? file.filename} referrerpolicy="no-referrer" />
      </div>
    {/if}
  {:else if mode === "pdf"}
    {#if coarse}
      {@render card("This device shows only the first page inline — open or download the PDF.")}
    {:else}
      <iframe class="av-frame av-pdf" src={url} referrerpolicy="no-referrer" title={file.filename}></iframe>
    {/if}
  {:else if mode === "card"}
    {@render card()}
  {:else if unreadable}
    {@render card(loaded?.status === "error" ? "The preview could not be loaded." : "Binary content — no text preview.")}
  {:else if text === null}
    <p class="av-loading" data-testid="av-loading">Loading…</p>
  {:else if mode === "markdown"}
    {#if truncated}{@render notice(`Showing the first ${limitLabel(MARKDOWN_LIMIT)} — download for the rest`)}{/if}
    <div class="av-doc" data-testid="av-markdown">
      <MarkdownView source={text} {assetUrls} />
    </div>
  {:else if mode === "mermaid" && !mermaidTooLong && diagram !== null && "svg" in diagram}
    <div class="av-scroll av-diagram" data-testid="av-diagram">
      <img class="av-img" src={diagramDataUrl(diagram.svg)} alt={file.caption ?? "diagram"} decoding="async" />
    </div>
  {:else if mode === "mermaid" && !mermaidTooLong && diagram === null}
    <p class="av-loading" data-testid="av-loading">Rendering…</p>
  {:else}
    {#if mode === "mermaid" && mermaidTooLong}
      {@render notice(`Too long to render (over ${MERMAID_MAX_CHARS.toLocaleString("en-US")} characters) — showing the source`)}
    {:else if mode === "mermaid" && diagram !== null && "error" in diagram}
      {@render notice(`mermaid: ${diagram.error}`)}
    {:else if kind === "markdown" && view !== "source"}
      {@render notice(`Too large to render (over ${limitLabel(MARKDOWN_LIMIT)}) — showing as text`)}
    {/if}
    {#if truncated && mode !== "mermaid"}
      {@render notice(`Showing the first ${limitLabel(TEXT_LIMIT)} — download for the rest`)}
    {/if}
    <pre class="av-code" data-testid="av-code"><code>{mode === "mermaid" ? text : codeText}</code></pre>
  {/if}
</div>

<style>
  .av {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .av-scroll {
    align-items: center;
    display: flex;
    flex: 1;
    justify-content: center;
    min-height: 0;
    overflow: auto;
    padding: var(--tk-space-3);
  }
  .av-scroll.zoomed {
    align-items: flex-start;
    justify-content: flex-start;
  }
  .av-checker {
    background: repeating-conic-gradient(color-mix(in srgb, var(--tk-text) 6%, transparent) 0 25%, transparent 0 50%) 0 0 /
      16px 16px;
  }
  .av-zoom {
    background: none;
    border: 0;
    cursor: zoom-in;
    display: flex;
    max-height: 100%;
    max-width: 100%;
    padding: 0;
  }
  .av-scroll.zoomed .av-zoom {
    max-height: none;
    max-width: none;
  }
  .av-img {
    display: block;
    max-height: 100%;
    max-width: 100%;
    object-fit: contain;
  }
  .av-zoom .av-img {
    cursor: zoom-in;
  }
  .av-img.zoomed {
    cursor: zoom-out;
    max-height: none;
    max-width: none;
  }
  .av-svg {
    min-width: min(240px, 100%);
  }
  .av-diagram {
    background: var(--tk-surface);
  }
  .av-frame {
    background: #fff;
    border: 0;
    display: block;
    flex: 1;
    min-height: 0;
    width: 100%;
  }
  .av-sandbox {
    align-items: center;
    background: color-mix(in srgb, var(--tk-status-doing) 10%, transparent);
    border-bottom: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-xs);
    gap: 6px;
    padding: 5px 14px;
  }
  .av-sandbox-text {
    flex: 1;
  }
  .av-sandbox button {
    flex: none;
  }
  .av-doc {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: var(--tk-space-3) var(--tk-space-4);
  }
  .av-code {
    background: var(--tk-bg);
    flex: 1;
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    line-height: 1.5;
    margin: 0;
    min-height: 0;
    overflow: auto;
    padding: var(--tk-space-3);
    tab-size: 2;
    white-space: pre;
  }
  .av-notice {
    background: color-mix(in srgb, var(--tk-status-doing) 12%, transparent);
    border-bottom: 1px solid var(--tk-border);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    padding: var(--tk-space-1) var(--tk-space-3);
  }
  .av-loading {
    color: var(--tk-text-muted);
    margin: 0;
    padding: var(--tk-space-4);
  }
  .av-card {
    align-items: center;
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--tk-space-2);
    justify-content: center;
    padding: var(--tk-space-5) var(--tk-space-4);
    text-align: center;
  }
  .av-card p {
    margin: 0;
  }
  .av-glyph {
    align-items: center;
    background: color-mix(in srgb, var(--tk-text) 7%, transparent);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    display: flex;
    font-family: var(--tk-font-mono);
    font-size: 22px;
    height: 56px;
    justify-content: center;
    width: 56px;
  }
  .av-card-name {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .av-card-meta,
  .av-card-note {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    overflow-wrap: anywhere;
  }
  .av-card-actions a {
    text-decoration: none;
  }
  .av-card-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
    justify-content: center;
  }
</style>
