<script lang="ts">
  // An edit session's actions (TCK-0099; shared by a ticket's documents and
  // the project's, TCK-pk5y).
  import type { Snippet } from "svelte";
  import type { EditorPane } from "../lib/editor.svelte.ts";

  let {
    pane,
    saving,
    blocked,
    onsave,
    ondone,
    children,
  }: {
    pane: EditorPane<string>;
    saving: boolean;
    /** Why nothing can be saved. */
    blocked?: string;
    onsave: () => void;
    ondone: () => void;
    /** Beside the buttons. */
    children?: Snippet;
  } = $props();
</script>

<button
  type="button"
  class="tk-btn tk-btn-primary"
  data-testid="editor-save"
  disabled={!pane.dirty || saving || blocked !== undefined}
  title={blocked}
  onclick={onsave}
>
  {saving ? "Saving…" : "Save ⌘S"}
</button>
<button type="button" class="tk-btn tk-btn-secondary" data-testid="editor-revert" disabled={!pane.dirty} onclick={() => pane.revert()}>
  Revert
</button>
<button type="button" class="tk-btn tk-btn-secondary" data-testid="editor-done" onclick={ondone}>Done</button>
{@render children?.()}
{#if pane.dirty}<span class="unsaved">unsaved</span>{/if}

<style>
  .unsaved {
    color: var(--tk-status-doing-ink);
  }
</style>
