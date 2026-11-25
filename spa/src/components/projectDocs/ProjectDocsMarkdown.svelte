<script lang="ts">
  // One document's text (TCK-k59a): the renderer with the project's links,
  // and its ticket ids as chips (without a menu: there is no ticket here to
  // link from).
  import { docRawUrl } from "../../api/projectDocs.ts";
  import { resolveDocImage, resolveDocLink, type DocIndex } from "../../lib/docLinks.ts";
  import type { PageHooks } from "../../lib/markdown/render.ts";
  import MarkdownView from "../MarkdownView.svelte";

  let {
    code,
    path,
    source,
    index,
    onrendered,
  }: {
    code: string;
    path: string;
    source: string;
    /** Steady: a new one renders the document again. */
    index: DocIndex;
    onrendered: (root: HTMLElement) => void;
  } = $props();

  const refs = $derived({ code });
  const page: PageHooks = $derived({
    resolveLink: (href) => resolveDocLink(path, href, index),
    resolveImage: (src) => {
      const file = resolveDocImage(path, src);
      return file === null ? null : docRawUrl(code, file);
    },
  });
</script>

<article class="doc" data-testid="docs-document" data-path={path}>
  <MarkdownView {source} {refs} {page} {onrendered} />
</article>

<style>
  .doc {
    max-width: 46rem;
    padding: 8px 32px 40px;
  }
  .doc :global(.md-render) {
    line-height: 1.55;
  }
  .doc :global(.md-render h1) {
    font-size: 24px;
    line-height: 1.25;
    margin: 18px 0 8px;
  }
  .doc :global(.md-render h2) {
    font-size: 18px;
    margin: 26px 0 8px;
  }
  .doc :global(.md-render li) {
    margin: 4px 0;
  }
  .doc :global(.md-render a:not(.tid, .md-broken)) {
    color: var(--tk-accent);
    text-underline-offset: 2px;
  }
  .doc :global(.md-render :not(pre) > code) {
    background: color-mix(in srgb, var(--tk-text) 7%, transparent);
    border-radius: 3px;
    font-size: 0.9em;
    padding: 0 0.25em;
  }
  .doc :global(.md-render th),
  .doc :global(.md-render td) {
    padding: 4px 10px;
  }
  @media (max-width: 48rem) {
    .doc {
      padding: 4px 16px 40px;
    }
  }
</style>
