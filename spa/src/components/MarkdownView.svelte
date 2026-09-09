<script lang="ts">
  // MarkdownView (TCK-0023) — renders markdown through the ported
  // position-tracking renderer (lib/markdown). By-construction DOM, no
  // innerHTML anywhere (the sanitization acceptance); the component just
  // mounts renderDocument's root and clears it on prop change. Warnings
  // (unrendered node types, leaf mismatches) surface as a small notice —
  // the ADR's "report, never silent" rule.
  import { renderDocument } from "../lib/markdown/render.ts";

  let {
    source = "",
    assetUrls,
  }: {
    source?: string;
    /** TCK-0088: filename → byte-route URL for `assets/<name>` image refs. */
    assetUrls?: Map<string, string>;
  } = $props();

  let host: HTMLElement | undefined = $state();
  let warnings: string[] = $state([]);

  $effect(() => {
    const target = host;
    if (!target) return;
    const result = renderDocument(source, document, { assetUrls });
    target.replaceChildren(result.root);
    warnings = result.warnings;
    return () => target.replaceChildren();
  });
</script>

<div class="md-view">
  {#if warnings.length > 0}
    <p class="md-warnings" data-testid="md-warnings">
      {warnings.length} rendering warning(s): {warnings.join("; ")}
    </p>
  {/if}
  <div bind:this={host}></div>
</div>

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
