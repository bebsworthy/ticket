<script lang="ts">
  // AssetActions (TCK-sf0w) — the panel's actions in the viewer's header
  // (AssetViewerDialog's `actions` slot).
  import type { AssetRow } from "../../api/types.ts";
  import { isTextKind } from "../../lib/assetKind.ts";
  import type { AssetAction } from "./actions.ts";
  import AssetIcon from "./AssetIcon.svelte";
  import AssetVersions from "./AssetVersions.svelte";

  let {
    asset,
    ticketId,
    code,
    readonly = false,
    onAction,
  }: {
    asset: AssetRow;
    ticketId: string;
    code: string | null;
    readonly?: boolean;
    onAction: (action: AssetAction) => void;
  } = $props();

  let versionsOpen = $state(false);
  let versionsButton: HTMLButtonElement | undefined = $state();
</script>

<button
  type="button"
  class="tk-btn tk-btn-ghost tk-btn-sm"
  data-testid="asset-viewer-copy"
  onclick={() => onAction("copy")}><AssetIcon name="copy" />Copy reference</button
>
{#if !readonly}
  <button
    type="button"
    class="tk-btn tk-btn-ghost tk-btn-sm"
    data-testid="asset-viewer-replace"
    onclick={() => onAction("replace")}><AssetIcon name="swap" />Replace</button
  >
  {#if isTextKind(asset.kind)}
    <button
      type="button"
      class="tk-btn tk-btn-ghost tk-btn-sm"
      data-testid="asset-viewer-edit"
      onclick={() => onAction("edit")}><AssetIcon name="code" />Edit text</button
    >
  {/if}
{/if}
<button
  type="button"
  class="tk-btn tk-btn-ghost tk-btn-sm"
  aria-expanded={versionsOpen}
  data-testid="asset-viewer-versions"
  bind:this={versionsButton}
  onclick={() => (versionsOpen = !versionsOpen)}><AssetIcon name="history" />Versions</button
>
{#if versionsOpen}
  <AssetVersions
    {ticketId}
    {code}
    {asset}
    anchor={versionsButton ?? null}
    onClose={() => (versionsOpen = false)}
    onReturnFocus={() => versionsButton?.focus({ preventScroll: true })}
  />
{/if}
