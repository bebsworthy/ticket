<script lang="ts">
  // AssetCaption (TCK-sf0w) — the caption in the viewer's footer, edited in
  // place (AssetViewerDialog's `caption` slot).
  import { tick } from "svelte";
  import type { AssetRow } from "../../api/types.ts";
  import AssetCaptionEdit from "./AssetCaptionEdit.svelte";
  import AssetIcon from "./AssetIcon.svelte";

  let { asset, ticketId, code }: { asset: AssetRow; ticketId: string; code: string | null } = $props();

  /** The asset being edited: a step to another one drops the edit. */
  let editing = $state<string | null>(null);
  let button: HTMLButtonElement | undefined = $state();

  async function done(): Promise<void> {
    editing = null;
    await tick();
    button?.focus({ preventScroll: true });
  }
</script>

{#if editing === asset.id}
  <div class="cap"><AssetCaptionEdit {ticketId} {code} {asset} onDone={() => void done()} /></div>
{:else}
  <span class="cap" class:empty={asset.caption === null} data-testid="asset-viewer-caption">{asset.caption ?? "No caption"}</span>
  <button
    type="button"
    class="tk-btn tk-btn-ghost tk-btn-sm"
    data-testid="asset-viewer-edit-caption"
    bind:this={button}
    onclick={() => (editing = asset.id)}><AssetIcon name="pen" />Edit caption</button
  >
{/if}

<style>
  .cap {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .cap.empty {
    color: var(--tk-text-muted);
    font-style: italic;
  }
</style>
