<script lang="ts">
  // One document and its comments (TCK-k59a, TCK-qg4r): the text a ticket's
  // documents are read and commented in, with the project's links, and its
  // ticket ids as chips (without a menu: there is no ticket here to link
  // from). `plain`: its source. Without `content` (it is gone, or cannot be
  // shown) its comments are a list. `actions`: what else there is to do with it.
  import type { Snippet } from "svelte";
  import { type DocComment } from "../../api/projectDocs.ts";
  import {
    filterFlags,
    firstThread,
    openCommentCount,
    visibleComments,
    type CommentFilter,
  } from "../../lib/commentDoc.ts";
  import { documentComments } from "../../lib/commentSubject.ts";
  import { nameOf, type DocIndex } from "../../lib/docLinks.ts";
  import { docPage } from "../../lib/docPage.ts";
  import CommentableDoc from "../CommentableDoc.svelte";
  import CommentFilterSelect from "../CommentFilterSelect.svelte";
  import CommentRows from "../CommentRows.svelte";
  import ThreadsChip from "../ThreadsChip.svelte";

  let {
    code,
    path,
    content,
    revision = "",
    comments,
    readonly = false,
    plain = false,
    index,
    ignored,
    actions,
    onrendered,
    onDraft,
    onToast,
  }: {
    code: string;
    path: string;
    content: string | undefined;
    /** The hash of the file `content` is of. */
    revision?: string;
    comments: DocComment[];
    /** No comment can be written. */
    readonly?: boolean;
    plain?: boolean;
    /** Steady: a new one renders the document again. */
    index: DocIndex;
    /** The files git ignores that it opens. Steady, as `index`. */
    ignored: ReadonlySet<string>;
    actions?: Snippet;
    onrendered: (root: HTMLElement) => void;
    onDraft: (unsaved: boolean) => void;
    onToast: (text: string) => void;
  } = $props();

  const subject = $derived(documentComments(code, path));
  const refs = $derived({ code });
  const page = $derived(docPage(code, path, index, ignored));

  let filter: CommentFilter = $state("open");
  const flags = $derived(filterFlags(filter));
  /** What was removed here: no read shows it any more. */
  let removed = $state.raw<DocComment[]>([]);
  function noteRemoved(comment: DocComment): void {
    removed = [...removed.filter((row) => row.id !== comment.id), comment];
  }

  const visible = $derived(visibleComments(comments, removed, flags.showRemoved, flags.showResolved));
  const open = $derived(openCommentCount(visible));
  const first = $derived(firstThread(visible));

  const hasComments = $derived(comments.length > 0 || removed.length > 0);

  let doc: CommentableDoc | undefined = $state();
</script>

{#if actions || hasComments}
  <div class="bar">
    {@render actions?.()}
    {#if hasComments}
      <div class="comments" data-testid="docs-comments">
        {#if content !== undefined && open > 0}
          <ThreadsChip count={open} what="document" onopen={() => first && doc?.openThreadFor(first)} />
        {/if}
        <CommentFilterSelect bind:value={filter} />
      </div>
    {/if}
  </div>
{/if}
{#if content === undefined && visible.length > 0}
  <div class="rows">
    <CommentRows
      rows={visible}
      heading={() => nameOf(path)}
      openTitle={() => "show this thread"}
      onopen={(row, quote) => {
        const { left, bottom } = quote.getBoundingClientRect();
        doc?.openThread(row.id, { x: left, y: bottom + 8 });
      }}
      {refs}
    />
  </div>
{/if}
<article class="doc" class:none={content === undefined} data-testid="docs-document" data-path={path}>
  <CommentableDoc
    bind:this={doc}
    {code}
    {subject}
    content={content ?? ""}
    {revision}
    {page}
    {plain}
    {comments}
    tombstones={removed}
    showRemoved={flags.showRemoved}
    showResolved={flags.showResolved}
    {readonly}
    {refs}
    {onDraft}
    {onToast}
    onRemoved={noteRemoved}
    {onrendered}
  />
</article>

<style>
  .bar {
    max-width: 46rem;
    padding: 12px 32px 0;
  }
  .bar,
  .comments {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2) var(--tk-space-3);
  }
  .comments {
    flex: 1;
  }
  .rows {
    max-width: 46rem;
    padding: 12px 32px;
  }
  .doc {
    max-width: 46rem;
    padding: 8px 32px 40px;
  }
  /* Only its threads, which open over the page. */
  .doc.none {
    padding: 0;
  }
  .doc.none :global(.cdoc-host) {
    display: none;
  }
  .doc :global(.cdoc-host .md-render) {
    line-height: 1.55;
  }
  .doc :global(.cdoc-host .md-render h1) {
    font-size: 24px;
    line-height: 1.25;
    margin: 18px 0 8px;
  }
  .doc :global(.cdoc-host .md-render h2) {
    font-size: 18px;
    margin: 26px 0 8px;
  }
  .doc :global(.cdoc-host .md-render li) {
    margin: 4px 0;
  }
  .doc :global(.cdoc-host .md-render a:not(.tid, .md-broken)) {
    color: var(--tk-accent);
    text-underline-offset: 2px;
  }
  .doc :global(.cdoc-host .md-render :not(pre) > code) {
    background: color-mix(in srgb, var(--tk-text) 7%, transparent);
    border-radius: 3px;
    font-size: 0.9em;
    padding: 0 0.25em;
  }
  .doc :global(.cdoc-host .md-render th),
  .doc :global(.cdoc-host .md-render td) {
    padding: 4px 10px;
  }
  @media (max-width: 48rem) {
    .bar,
    .rows {
      padding-left: 16px;
      padding-right: 16px;
    }
    .doc {
      padding: 4px 16px 40px;
    }
  }
</style>
