<script lang="ts">
  // MarkdownView (TCK-0023) — renders markdown through the ported
  // position-tracking renderer (lib/markdown). By-construction DOM, no
  // innerHTML anywhere (the sanitization acceptance); the component just
  // mounts renderDocument's root and clears it on prop change. Warnings
  // (unrendered node types, leaf mismatches) surface as a small notice —
  // the ADR's "report, never silent" rule.
  //
  // TCK-0099: `inline` renders one-line prose (question text, suggestion
  // rows) inside phrasing content — a span host, and a lone paragraph is
  // unwrapped into a span so `code`/**bold** sit in the line instead of
  // a block. Multi-block sources keep their blocks (still by-construction
  // DOM: the paragraph's own nodes MOVE, nothing is re-parsed).
  //
  // TCK-hg07: after mounting, a post-render pass hydrates mermaid fences
  // (lib/markdown/mermaid.ts — lazy, only when a fence exists) and joins
  // its warnings; the effect reads `theme.applied`, so a theme switch
  // re-themes diagrams (from the cache, or one new render). A click on a
  // markdown image or diagram opens the shared Lightbox.
  //
  // TCK-xfx1: with `assets` a second pass embeds the ticket's assets
  // (lib/markdown/embeds.ts): chips in the line, cards and diagrams in
  // block hosts, whose click goes to `onOpenAsset`.
  //
  // TCK-ag4w: with `refs` the project's ticket ids in the text become chips
  // (lib/ticketRefs.svelte.ts). Never inside a button (the inbox rows).
  //
  // TCK-k59a: with `page` the source is a project document. Its links are
  // real ones: a plain click routes, a fragment too (the page scrolls to it).
  import { untrack } from "svelte";
  import { renderDocument, type PageHooks } from "../lib/markdown/render.ts";
  import { hydrateDiagrams } from "../lib/markdown/mermaid.ts";
  import { hydrateAssetEmbeds } from "../lib/markdown/embeds.ts";
  import { theme } from "../lib/theme.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { lightboxTarget, type LightboxImage } from "../lib/markdown/lightbox.ts";
  import { useTicketRefs, type TicketRefs } from "../lib/ticketRefs.svelte.ts";
  import type { AssetRow } from "../api/types.ts";
  import Lightbox from "./Lightbox.svelte";

  let {
    source = "",
    assetUrls,
    assets,
    onOpenAsset,
    inline = false,
    refs,
    page,
    onrendered,
  }: {
    source?: string;
    /** TCK-0099: phrasing-content mode (see the header note). */
    inline?: boolean;
    /** TCK-0088: filename → byte-route URL for `assets/<name>` image refs. */
    assetUrls?: Map<string, string>;
    /** TCK-xfx1: the rows behind `assetUrls`, for the embeds; a click on one
     * calls `onOpenAsset`. */
    assets?: Map<string, AssetRow>;
    onOpenAsset?: (aid: string) => void;
    /** TCK-ag4w: show ticket references (see the header note). */
    refs?: TicketRefs;
    /** TCK-k59a: how a project document's links and images resolve. */
    page?: PageHooks;
    /** After each render, with its root. */
    onrendered?: (root: HTMLElement) => void;
  } = $props();

  let host: HTMLElement | undefined = $state();
  let warnings: string[] = $state([]);
  let lightbox = $state<LightboxImage | null>(null);

  const ticketRefs = useTicketRefs(
    () => refs,
    () => source,
  );

  $effect(() => {
    const target = host;
    if (!target) return;
    const scheme = theme.applied;
    const result = renderDocument(source, document, { assetUrls, page });
    let rendered: HTMLElement = result.root;
    const lone = result.root.children.length === 1 ? result.root.firstElementChild : null;
    if (inline && lone?.tagName === "P") {
      const span = document.createElement("span");
      span.className = "md-render md-inline";
      span.append(...Array.from(lone.childNodes));
      rendered = span;
    }
    void ticketRefs.key;
    ticketRefs.wrap(result.leaves, target);
    target.replaceChildren(rendered);
    warnings = result.warnings;
    untrack(() => onrendered?.(rendered));
    const pass = new AbortController();
    const passes = [hydrateDiagrams(rendered, { scheme, signal: pass.signal })];
    if (assets && assetUrls) {
      passes.push(
        hydrateAssetEmbeds(rendered, {
          assets,
          urls: assetUrls,
          scheme,
          signal: pass.signal,
          inline,
          onOpen: (aid) => onOpenAsset?.(aid),
        }),
      );
    }
    void Promise.all(passes).then((extra) => {
      if (!pass.signal.aborted && extra.flat().length > 0) warnings = [...result.warnings, ...extra.flat()];
    });
    return () => {
      pass.abort();
      target.replaceChildren();
    };
  });

  // After the render effect: a status or title change repaints in place.
  $effect(() => {
    if (host) ticketRefs.paint(host);
  });

  function onClick(event: MouseEvent): void {
    if (page && followLink(event)) return;
    const image = lightboxTarget(event.target);
    if (image) lightbox = image;
  }

  function followLink(event: MouseEvent): boolean {
    const link = (event.target as Element | null)?.closest?.<HTMLAnchorElement>("a.md-page, a.md-fragment");
    if (!link) return false;
    if (isPlainClick(event)) {
      event.preventDefault();
      const href = link.getAttribute("href") ?? "";
      router.go(href.startsWith("#") ? location.pathname + href : href);
    }
    return true;
  }
</script>

{#if inline}
  <span class="md-view" data-testid="md-render">
    {#if warnings.length > 0}
      <span class="md-warnings" data-testid="md-warnings">
        {warnings.length} rendering warning(s): {warnings.join("; ")}
      </span>
    {/if}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <span bind:this={host} onclick={onClick}></span>
  </span>
{:else}
  <div class="md-view" data-testid="md-render">
    {#if warnings.length > 0}
      <p class="md-warnings" data-testid="md-warnings">
        {warnings.length} rendering warning(s): {warnings.join("; ")}
      </p>
    {/if}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div bind:this={host} onclick={onClick}></div>
  </div>
{/if}

{#if lightbox}
  <Lightbox
    src={lightbox.src}
    alt={lightbox.alt}
    surface={lightbox.diagram}
    testid="md-lightbox"
    onClose={() => (lightbox = null)}
  />
{/if}

<style>
  .md-view :global(.md-render) {
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  .md-view :global(.md-render pre) {
    background: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    padding: var(--tk-space-3);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    overflow-x: auto;
  }
  .md-view :global(.md-render code) {
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
  }
  /* TCK-0099: inline prose — a code span reads as a chip in the line. */
  .md-view :global(.md-inline code) {
    background: color-mix(in srgb, var(--tk-text) 8%, transparent);
    border-radius: 3px;
    font-size: 0.92em;
    padding: 0 0.25em;
  }
  .md-view :global(.md-inline p) {
    margin: 0;
  }
  .md-view :global(.md-render table) {
    border-collapse: collapse;
    margin: var(--tk-space-3) 0;
  }
  .md-view :global(.md-render th),
  .md-view :global(.md-render td) {
    border: 1px solid var(--tk-border);
    padding: var(--tk-space-1) var(--tk-space-2);
    text-align: left;
  }
  .md-view :global(.md-render blockquote) {
    border-left: 3px solid var(--tk-border);
    margin: var(--tk-space-3) 0;
    padding-left: var(--tk-space-3);
    color: var(--tk-text-muted);
  }
  .md-view :global(.md-render .raw-html),
  .md-view :global(.md-render .raw-inline) {
    color: var(--tk-text-muted);
  }
  .md-view :global(.md-render .unsafe-link) {
    color: var(--tk-danger);
    text-decoration: line-through;
  }
  .md-warnings {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
  }
</style>
