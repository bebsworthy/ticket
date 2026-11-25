<script lang="ts">
  // One document being edited (TCK-pk5y): the ticket editor's source and
  // preview, over the file's text. The comments are to be read here, not
  // written: the first key typed would lose one being written. Also of a
  // document that is not there yet (TCK-xrwq).
  import { untrack, type Snippet } from "svelte";
  import type { DocComment } from "../../api/projectDocs.ts";
  import { documentComments } from "../../lib/commentSubject.ts";
  import type { DocIndex } from "../../lib/docLinks.ts";
  import { docPage } from "../../lib/docPage.ts";
  import type { EditorPane } from "../../lib/editor.svelte.ts";
  import { tooManyCells } from "../../lib/projectDocs.ts";
  import CommentableDoc from "../CommentableDoc.svelte";
  import EditorActions from "../EditorActions.svelte";
  import SourceEditor from "../SourceEditor.svelte";
  import StaleNotice from "../StaleNotice.svelte";

  let {
    code,
    path,
    pane,
    saving,
    blocked,
    gone,
    comments,
    index,
    ignored,
    tight,
    onsave,
    ondone,
    onreload,
    onToast,
    children,
  }: {
    code: string;
    path: string;
    pane: EditorPane<string>;
    saving: boolean;
    /** Why nothing can be saved. */
    blocked?: string;
    /** There is no text to edit any more. */
    gone: boolean;
    comments: DocComment[];
    /** Steady: a new one renders the preview again. */
    index: DocIndex;
    /** The files git ignores that the saved document opens. Steady, as
     * `index`. */
    ignored: ReadonlySet<string>;
    /** A narrow page. */
    tight: boolean;
    onsave: () => void;
    ondone: () => void;
    onreload?: () => void;
    onToast: (text: string) => void;
    /** Above the actions. */
    children?: Snippet;
  } = $props();

  const subject = $derived(documentComments(code, path));
  const refs = $derived({ code });
  const page = $derived(docPage(code, path, index, ignored));

  // Rendering a long text takes longer than a key: it waits for a pause.
  const LONG = 40_000;
  const PAUSE_MS = 300;
  const text = $derived(pane.canonical);
  let rested = $state(untrack(() => pane.canonical));
  $effect(() => {
    const now = text;
    if (now.length <= LONG) return;
    const timer = setTimeout(() => (rested = now), PAUSE_MS);
    return () => clearTimeout(timer);
  });
  const rendered = $derived(text.length <= LONG ? text : rested);
  const dense = $derived(tooManyCells(rendered));
</script>

<div class="editor" class:tight data-testid="docs-editor" data-path={path}>
  {@render children?.()}
  <div class="toolbar" data-testid="doc-toolbar">
    <EditorActions {pane} {saving} {blocked} {onsave} {ondone}>
      {#if dense}<span class="plain" data-testid="editor-no-preview">No preview: too many table cells</span>{/if}
    </EditorActions>
  </div>
  {#if gone}
    <StaleNotice text="This file is gone, or cannot be shown any more — your draft is kept" />
  {:else if pane.stale}
    <StaleNotice text="This file changed on disk — your draft is untouched; reload to see" {onreload} />
  {/if}
  <!-- The same textarea, with a preview or without. -->
  <SourceEditor {pane} {tight} preview={dense ? undefined : preview} />
</div>

{#snippet preview()}
  <CommentableDoc
    {code}
    {subject}
    content={rendered}
    {page}
    {comments}
    showResolved={false}
    locked={pane.dirty || rendered !== text}
    uncommented={children !== undefined}
    readonly
    {refs}
    {onToast}
  />
{/snippet}

<style>
  .editor {
    display: flex;
    flex-direction: column;
    padding: 4px 32px 40px;
  }
  /* As on a ticket's page (Detail.svelte). */
  .toolbar {
    align-items: center;
    background: var(--tk-surface);
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2) var(--tk-space-3);
    margin-bottom: var(--tk-space-2);
    padding: var(--tk-space-2) 0;
    position: sticky;
    top: 0;
    z-index: 20;
  }
  .editor :global(.cdoc-host .md-render a:not(.tid, .md-broken)) {
    color: var(--tk-accent);
  }
  .plain {
    margin-left: auto;
  }
  .tight .toolbar {
    border-top: 1px solid var(--tk-border);
    bottom: 0;
    margin: var(--tk-space-2) -32px 0;
    order: 2;
    padding: var(--tk-space-2) 32px calc(var(--tk-space-2) + env(safe-area-inset-bottom, 0px));
    top: auto;
  }
  .tight.editor {
    padding-bottom: 0;
  }
  @media (max-width: 48rem) {
    .editor {
      padding: 12px 16px 0;
    }
    .tight .toolbar {
      margin-left: -16px;
      margin-right: -16px;
      padding-left: 16px;
      padding-right: 16px;
    }
  }
</style>
