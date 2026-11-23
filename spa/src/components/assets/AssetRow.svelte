<script lang="ts">
  // AssetRow (TCK-sf0w) — one asset: tile, filename and version, caption,
  // kind · size · age; Copy reference and ⋯ on hover, focus or touch.
  // The tile's button is the row's one tab stop (roving, the panel's) and
  // its whole click target is the row; everything else in it is reached
  // through the row's keys or the menu.
  import type { AssetRow } from "../../api/types.ts";
  import { assetDownloadUrl } from "../../api/assets.ts";
  import { embedsAsImage, humanSize, KIND_META, kindOf } from "../../lib/assetKind.ts";
  import { splitName } from "../../lib/assetUpload.svelte.ts";
  import { compact } from "../../lib/compact.svelte.ts";
  import { absoluteStamp, ageAgo } from "../../lib/questions.ts";
  import type { AssetAction } from "./actions.ts";
  import AssetCaptionEdit from "./AssetCaptionEdit.svelte";
  import AssetIcon from "./AssetIcon.svelte";
  import AssetMenu from "./AssetMenu.svelte";
  import AssetRename from "./AssetRename.svelte";
  import AssetTile from "./AssetTile.svelte";
  import AssetVersions from "./AssetVersions.svelte";

  let {
    asset,
    ticketId,
    code,
    url,
    tabbable,
    readonly = false,
    leaving = false,
    editing = null,
    menuOpen = $bindable(false),
    versionsOpen = false,
    onAction,
    onFocus,
    onEditDone,
    onVersionsClose,
    onReturnFocus,
  }: {
    asset: AssetRow;
    ticketId: string;
    code: string | null;
    /** The versioned byte URL. */
    url: string;
    tabbable: boolean;
    readonly?: boolean;
    /** Removed, its undo still standing. */
    leaving?: boolean;
    editing?: "caption" | "rename" | null;
    menuOpen?: boolean;
    versionsOpen?: boolean;
    onAction: (action: AssetAction) => void;
    onFocus: () => void;
    onEditDone: () => void;
    onVersionsClose: () => void;
    onReturnFocus: () => void;
  } = $props();

  const kind = $derived(kindOf(asset));
  /** An image says its format; `other` can only be downloaded. */
  const kindText = $derived(
    kind === "image"
      ? splitName(asset.filename).ext.slice(1).toUpperCase() || KIND_META.image.label
      : kind === "other"
        ? "Other"
        : KIND_META[kind].label,
  );
  const src = $derived(embedsAsImage(kind) ? url : null);
  let rowEl: HTMLElement | undefined = $state();

  function onRowClick(event: MouseEvent): void {
    if (leaving || editing !== null) return;
    if ((event.target as Element).closest("button, a, input")) return;
    onAction("open");
  }
</script>

<!-- A pointer shortcut for the tile's button, which is the control. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<li
  class="row"
  class:leaving
  class:editing={editing !== null}
  class:menu-open={menuOpen || versionsOpen}
  data-testid={`asset-${asset.id}`}
  data-leaving={leaving ? "" : undefined}
  aria-hidden={leaving ? "true" : undefined}
  inert={leaving}
  bind:this={rowEl}
  onclick={onRowClick}
>
  <button
    type="button"
    class="open"
    tabindex={tabbable ? 0 : -1}
    aria-label={`Open ${asset.filename}`}
    aria-keyshortcuts={readonly ? "Enter c ." : "Enter c F2 . Delete"}
    data-asset-open={asset.id}
    data-testid={`asset-open-${asset.id}`}
    onfocus={onFocus}
    onclick={() => onAction("open")}
  >
    <AssetTile {asset} {src} />
  </button>
  <div class="body">
    {#if editing === "rename"}
      <AssetRename {ticketId} {code} {asset} onDone={onEditDone} />
    {:else}
      <div class="name">
        <span class="fn" title={asset.filename}>{asset.filename}</span>{#if asset.version > 1}<span class="ver" data-testid={`asset-version-${asset.id}`}>v{asset.version}</span>{/if}
      </div>
      {#if editing === "caption"}
        <AssetCaptionEdit {ticketId} {code} {asset} onDone={onEditDone} />
      {:else}
        {#if !leaving}
          {#if readonly || compact.current}
            <p class="cap" class:empty={asset.caption === null} title={asset.caption} data-testid={`asset-caption-${asset.id}`}>
              {asset.caption ?? "No caption"}
            </p>
          {:else}
            <button
              type="button"
              class="cap"
              class:empty={asset.caption === null}
              tabindex={-1}
              title={asset.caption ?? "Add a caption"}
              aria-label={`Edit caption: ${asset.caption ?? "No caption"}`}
              data-testid={`asset-caption-${asset.id}`}
              onclick={() => onAction("caption")}>{asset.caption ?? "No caption"}</button
            >
          {/if}
        {/if}
        <p class="meta" data-testid={`asset-meta-${asset.id}`} title={absoluteStamp(asset.updated_at)}>
          {kindText} · {humanSize(asset.size)} · {leaving ? "removed" : ageAgo(asset.updated_at)}{kind === "other" && !leaving
            ? " · download only"
            : ""}
        </p>
      {/if}
    {/if}
  </div>
  {#if editing === null && !leaving}
    <div class="acts">
      {#if !compact.current}
        <button
          type="button"
          class="tk-iconbtn"
          tabindex={-1}
          aria-label={`Copy reference to ${asset.filename}`}
          title="Copy reference (c)"
          data-testid={`asset-copy-${asset.id}`}
          onclick={() => onAction("copy")}
        >
          <AssetIcon name="copy" />
        </button>
      {/if}
      <AssetMenu
        {asset}
        {readonly}
        downloadHref={assetDownloadUrl(url)}
        bind:open={menuOpen}
        {onAction}
        {onReturnFocus}
      />
    </div>
  {/if}
</li>
{#if versionsOpen}
  <AssetVersions {ticketId} {code} {asset} anchor={rowEl ?? null} onClose={onVersionsClose} {onReturnFocus} />
{/if}

<style>
  .row {
    align-items: center;
    border-radius: var(--tk-radius);
    cursor: pointer;
    display: grid;
    gap: 10px;
    grid-template-columns: 40px minmax(0, 1fr) auto;
    padding: 6px;
    position: relative;
  }
  .row:hover,
  .row.menu-open {
    background: color-mix(in srgb, var(--tk-text) 5%, transparent);
  }
  .row:has(> .open:focus-visible) {
    outline: 2px solid var(--tk-accent);
    outline-offset: -2px;
  }
  .row.editing {
    background: color-mix(in srgb, var(--tk-accent) 5%, transparent);
    cursor: default;
  }
  .row.leaving {
    background: none;
    cursor: default;
    opacity: 0.35;
    text-decoration: line-through;
  }
  .open {
    background: none;
    border: 0;
    cursor: pointer;
    display: block;
    outline: none;
    padding: 0;
  }
  .body {
    min-width: 0;
  }
  .name {
    align-items: center;
    display: flex;
    gap: 6px;
    min-width: 0;
  }
  .fn {
    font-size: var(--tk-font-size-sm);
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ver {
    border: 1px solid var(--tk-border);
    border-radius: 999px;
    color: var(--tk-text-muted);
    flex: none;
    font: 500 10px/1.5 var(--tk-font-mono);
    padding: 0 5px;
  }
  .cap {
    background: none;
    border: 0;
    color: var(--tk-text);
    cursor: inherit;
    display: block;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    margin: 0;
    max-width: 100%;
    min-height: 0;
    overflow: hidden;
    padding: 0;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  button.cap {
    cursor: text;
  }
  .cap.empty {
    color: var(--tk-text-muted);
    font-style: italic;
  }
  .meta {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .acts {
    display: flex;
    gap: 2px;
    opacity: 0;
  }
  .row:hover .acts,
  .row:focus-within .acts,
  .row.menu-open .acts {
    opacity: 1;
  }
  @media (max-width: 767.98px), (pointer: coarse) {
    .row {
      grid-template-columns: 48px minmax(0, 1fr) auto;
      min-height: 60px;
      padding: 8px 4px;
    }
    .acts {
      opacity: 1;
    }
  }
</style>
