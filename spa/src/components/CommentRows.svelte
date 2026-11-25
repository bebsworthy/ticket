<script lang="ts" generics="Row extends CommentRow">
  // Comments as a list (TCK-0099): a ticket's Comments tab, and a project
  // document that cannot be shown (TCK-qg4r). No author column: a ticket's
  // comments are author-blind (SPEC §4.2).
  import type { AssetRow, CommentRow } from "../api/types.ts";
  import { absoluteStamp, ageAgo } from "../lib/questions.ts";
  import type { TicketRefs } from "../lib/ticketRefs.svelte.ts";
  import CloseNote from "./CloseNote.svelte";
  import MarkdownView from "./MarkdownView.svelte";

  let {
    rows,
    heading,
    openTitle,
    onopen,
    assetUrls,
    assets,
    onOpenAsset,
    refs,
  }: {
    rows: Row[];
    /** What a row's text is called. */
    heading: (row: Row) => string;
    openTitle: (row: Row) => string;
    onopen: (row: Row, quote: HTMLElement) => void;
    assetUrls?: Map<string, string>;
    assets?: Map<string, AssetRow>;
    onOpenAsset?: (aid: string) => void;
    refs?: TicketRefs;
  } = $props();

  /** One excerpt line for a row's quoted anchor (whitespace runs collapse;
   * long anchors cap at 120 chars). */
  function excerpt(text: string): string {
    const flat = text.replace(/\s+/g, " ").trim();
    const chars = [...flat];
    return chars.length > 120 ? `${chars.slice(0, 119).join("")}…` : flat;
  }
</script>

<ul class="threads">
  {#each rows as row (row.id)}
    <!-- The quoted anchor IS the jump (a button — the body is rendered
         markdown, which may carry links, so the whole row can't be one). -->
    <li
      class="thread-row"
      class:closed={row.status === "closed"}
      class:removed={!!row.deleted_at}
      data-testid="comment-row"
      data-comment-id={row.id}
      data-status={row.status}
    >
      <p class="thread-meta">
        <span class="thread-doc">{heading(row)}</span>
        <span class="thread-status" data-status={row.status}>{row.status === "closed" ? "resolved" : row.status}</span>
        {#if row.drifted}<span class="thread-flag">drifted</span>{/if}
        {#if row.file_missing}<span class="thread-flag">file missing</span>{/if}
        {#if row.deleted_at}<span class="thread-flag">removed</span>{/if}
        <span class="thread-age" title={absoluteStamp(row.date)}>{ageAgo(row.date)}</span>
      </p>
      <button
        type="button"
        class="thread-quote"
        data-testid="comment-row-open"
        title={openTitle(row)}
        onclick={(event) => onopen(row, event.currentTarget)}
      >{excerpt(row.src_text)}</button>
      <div class="thread-body" data-testid="comment-row-text">
        <MarkdownView source={row.text} {assetUrls} {assets} {onOpenAsset} {refs} />
      </div>
      {#if row.note}<CloseNote {row} />{/if}
    </li>
  {/each}
</ul>

<style>
  .threads {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .thread-row {
    background: color-mix(in srgb, var(--tk-surface) 65%, transparent);
    border: 1px solid var(--tk-border);
    border-left: 3px solid var(--tk-comment);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  .thread-row.closed {
    border-left-color: var(--tk-border);
  }
  .thread-row.closed .thread-body,
  .thread-row.removed .thread-body {
    color: var(--tk-text-muted);
  }
  .thread-row.removed .thread-quote {
    text-decoration: line-through;
  }
  .thread-meta {
    align-items: baseline;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    margin: 0;
  }
  .thread-doc {
    color: var(--tk-text);
  }
  .thread-status[data-status="open"] {
    color: var(--tk-status-doing-ink);
  }
  .thread-flag {
    color: var(--tk-danger);
  }
  .thread-age {
    margin-left: auto;
  }
  .thread-quote {
    background: none;
    border: none;
    border-left: 3px solid var(--tk-border);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0 0 0 var(--tk-space-2);
    text-align: left;
  }
  .thread-quote:hover,
  .thread-quote:focus-visible {
    border-left-color: var(--tk-accent);
    color: var(--tk-accent);
  }
  .thread-body {
    font-size: var(--tk-font-size-sm);
  }
  .thread-body :global(.md-render > :first-child) {
    margin-top: 0;
  }
  .thread-body :global(.md-render > :last-child) {
    margin-bottom: 0;
  }
</style>
