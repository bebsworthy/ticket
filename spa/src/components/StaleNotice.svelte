<script lang="ts" module>
  /** The toast of a save refused as stale (TCK-0137). */
  export const STALE_TEXT = "changed elsewhere — reload sources, or save again to overwrite";
</script>

<script lang="ts">
  // The text being edited is not the server's any more (TCK-0025; shared by
  // a ticket's documents and the project's, TCK-pk5y).
  let { text, onreload }: { text: string; onreload?: () => void } = $props();
</script>

<div class="external" role="status" data-testid="external-change">
  <span>{text}</span>
  {#if onreload}
    <button type="button" class="tk-btn tk-btn-secondary" data-testid="editor-reload" onclick={onreload}>
      Reload sources
    </button>
  {/if}
</div>

<style>
  .external {
    align-items: center;
    background: color-mix(in srgb, var(--tk-danger) 8%, transparent);
    border: 1px solid var(--tk-danger);
    border-radius: var(--tk-radius);
    color: var(--tk-danger);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
    justify-content: space-between;
    margin-bottom: var(--tk-space-3);
    padding: var(--tk-space-2) var(--tk-space-3);
  }
</style>
