<script lang="ts">
  // The editor's source, and beside it what it renders to (TCK-0025; shared
  // by a ticket's documents and the project's, TCK-pk5y): a plain textarea,
  // mono and soft-wrapped, where Tab inserts a tab and Esc leaves the field.
  import type { Snippet } from "svelte";
  import type { Attachment } from "svelte/attachments";
  import { insertAtCaret } from "../lib/textInsert.ts";
  import type { EditorPane } from "../lib/editor.svelte.ts";

  let {
    pane,
    area = $bindable(null),
    attach = () => {},
    tight = false,
    stacked = tight,
    preview,
  }: {
    pane: EditorPane<string>;
    /** The textarea. */
    area?: HTMLTextAreaElement | null;
    attach?: Attachment<HTMLTextAreaElement>;
    /** A narrow page: the preview is below, and soon reached. */
    tight?: boolean;
    /** The preview is below. */
    stacked?: boolean;
    /** None: the source has the whole width. */
    preview?: Snippet;
  } = $props();

  function onkeydown(event: KeyboardEvent & { currentTarget: EventTarget & HTMLTextAreaElement }): void {
    if (event.key === "Escape") {
      event.preventDefault();
      event.currentTarget.blur();
      return;
    }
    if (event.key === "Tab" && !event.shiftKey && !event.metaKey && !event.ctrlKey && !event.altKey) {
      // Plain textarea floor (spec: mono + tab support): insert a literal
      // tab at the caret; the canonicalizer owns every other byte rule.
      event.preventDefault();
      insertAtCaret(event.currentTarget, "\t", (text) => pane.setDraft(text));
    }
  }
</script>

<!-- TCK-0099: the source soft-wraps (pre-wrap — tabs and runs of spaces stay
     literal; long lines no longer cut off). -->
<div class="split" class:tight class:stacked={stacked || !preview} class:alone={!preview} data-testid="editor-split">
  <textarea
    bind:this={area}
    class="source"
    data-testid="editor-source"
    data-tab={pane.tab}
    aria-label="markdown source"
    spellcheck="false"
    placeholder="markdown source"
    value={pane.draft}
    oninput={(event) => pane.setDraft(event.currentTarget.value)}
    {onkeydown}
    {@attach attach}
  ></textarea>
  {#if preview}
    <div class="preview" data-testid="editor-preview">{@render preview()}</div>
  {/if}
</div>

<style>
  .split {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    overflow: hidden;
  }
  .split.stacked {
    grid-template-columns: minmax(0, 1fr);
  }
  .source {
    background: var(--tk-bg);
    border: none;
    border-right: 1px solid var(--tk-border);
    color: var(--tk-text);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    line-height: 1.5;
    min-height: 26rem;
    padding: var(--tk-space-3);
    resize: vertical;
    /* TCK-0099: soft-wrap (was `pre` — long lines ran off the edge). */
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  /* TCK-0078 (F6/F8): the stacked editor has a shorter source floor so the
     preview is reachable sooner. */
  .tight .source {
    min-height: 16rem;
  }
  .alone .source {
    border-right: none;
    min-height: 60vh;
  }
  .preview {
    background: var(--tk-surface);
    overflow-y: auto;
    padding: var(--tk-space-3);
    max-height: 40rem;
  }
</style>
