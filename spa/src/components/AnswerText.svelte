<script lang="ts">
  // AnswerText (TCK-czk2) — what a person wrote to the agent: a free answer,
  // a note on a choice, a clarify note. Markdown like the question's context
  // (assets embed, a click opens the host's viewer), laid out as the plain
  // text it usually is: it flows in its host's line, and line breaks, blank
  // lines between paragraphs and literal HTML read as typed.
  //
  // `inline` is the one-line rows' form (QuestionOutcome, the inbox list):
  // chips instead of cards, and small images.
  import type { AssetRow } from "../api/types.ts";
  import type { TicketRefs } from "../lib/ticketRefs.svelte.ts";
  import MarkdownView from "./MarkdownView.svelte";

  let {
    source,
    inline = false,
    quoted = false,
    assetUrls,
    assets,
    onOpenAsset,
    refs,
    testid,
  }: {
    source: string;
    inline?: boolean;
    /** Quote marks around a text that is prose only (no block, no image). */
    quoted?: boolean;
    assetUrls?: Map<string, string>;
    assets?: Map<string, AssetRow>;
    onOpenAsset?: (aid: string) => void;
    refs?: TicketRefs;
    testid?: string;
  } = $props();
</script>

<div class="text" class:inline class:quoted data-testid={testid}>
  <MarkdownView {source} {inline} {assetUrls} {assets} {onOpenAsset} {refs} />
</div>

<style>
  .text,
  .text :global(.md-view),
  .text :global(.md-view > div),
  .text :global(.md-render),
  .text :global(.md-render > p:not(.md-embed-host)) {
    display: inline;
  }
  .text :global(.md-render) {
    line-height: inherit;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  /* The blank line between two paragraphs. */
  .text :global(.md-render > p + p)::before {
    content: "\A\A";
  }
  .quoted :global(.md-render:not(:has(img, button:not(.tref-more), ul, ol, pre, table, blockquote, hr, h1, h2, h3, h4, h5, h6)))::before {
    content: "“";
  }
  .quoted :global(.md-render:not(:has(img, button:not(.tref-more), ul, ol, pre, table, blockquote, hr, h1, h2, h3, h4, h5, h6)))::after {
    content: "”";
  }

  .text :global(.md-render > :is(ul, ol, pre, table, blockquote, h1, h2, h3, h4, h5, h6)) {
    margin: var(--tk-space-1) 0;
  }
  .text :global(.md-render > :last-child) {
    margin-bottom: 0;
  }
  .text :global(.md-render :is(ul, ol)) {
    padding-left: 20px;
  }
  /* Not the nested bullet of the list a row sits in. */
  .text :global(.md-render > ul) {
    list-style: disc;
  }
  .text :global(.md-render li > :is(p, ul, ol)) {
    margin: 0;
  }
  .text :global(.md-render :is(h1, h2, h3, h4, h5, h6)) {
    font-size: 1.05em;
  }
  .text :global(.md-render :not(pre) > code) {
    background: color-mix(in srgb, var(--tk-text) 8%, transparent);
    border-radius: 3px;
    font-size: 0.92em;
    padding: 0 0.25em;
  }
  .text :global(.md-render :is(.raw-html, .raw-inline)) {
    background: none;
    border: 0;
    color: inherit;
    font: inherit;
    padding: 0;
    white-space: pre-wrap;
  }
  /* Wide tables and code scroll inside their own block, never the page. */
  .text :global(table) {
    display: block;
    max-width: 100%;
    overflow-wrap: normal;
    overflow-x: auto;
  }
  .text :global(pre) {
    max-width: 100%;
    overflow-x: auto;
  }
  .inline :global(img.md-img) {
    max-height: 6rem;
    vertical-align: top;
  }
</style>
