<script lang="ts">
  // UploadQueue (TCK-sf0w) — the rows of a ticket's uploads
  // (lib/assetUpload.svelte.ts): progress with a cancel, the failures with
  // what went wrong and what to do, and the questions about a taken name.
  import type { AssetKind, AssetRow } from "../../api/types.ts";
  import { humanSize } from "../../lib/assetKind.ts";
  import type { UploadItem, UploadQueue } from "../../lib/assetUpload.svelte.ts";
  import AssetIcon from "./AssetIcon.svelte";
  import AssetTile from "./AssetTile.svelte";

  let {
    queue,
    assets,
  }: {
    queue: UploadQueue;
    /** The ticket's live assets. */
    assets: AssetRow[];
  } = $props();

  // A done row whose asset the list has by now is the list's.
  const rows = $derived(
    queue.items.filter(
      (item) =>
        item.status !== "clash" &&
        !(item.asset && assets.some((row) => row.id === item.asset!.id && row.sha256 === item.asset!.sha256)),
    ),
  );
  const clashes = $derived(queue.items.filter((item) => item.status === "clash"));

  // The browser's guess, for this tile only: the server's `kind` decides
  // once the file is an asset.
  const GUESS: Record<string, AssetKind> = {
    "application/json": "json",
    "application/pdf": "pdf",
    "image/svg+xml": "svg",
    "text/html": "html",
    "text/markdown": "markdown",
  };
  const guess = (item: UploadItem) => ({
    filename: item.name,
    kind: GUESS[item.file.type] ?? (item.file.type.startsWith("text/") ? "text" : "other"),
  });

  // A picture on its way shows itself; its object URL goes with the row.
  const previews = new Map<UploadItem, string>();
  function preview(item: UploadItem): string | null {
    if (!item.file.type.startsWith("image/") || typeof URL.createObjectURL !== "function") return null;
    let url = previews.get(item);
    if (url === undefined) previews.set(item, (url = URL.createObjectURL(item.file)));
    return url;
  }
  $effect(() => {
    const live = new Set(queue.items);
    for (const [item, url] of previews) {
      if (live.has(item)) continue;
      URL.revokeObjectURL(url);
      previews.delete(item);
    }
  });
  $effect(() => () => {
    for (const url of previews.values()) URL.revokeObjectURL(url);
    previews.clear();
  });

  /** `1.1 of 2.4 MiB`: both in the total's unit. */
  function progress(loaded: number, total: number): string {
    const text = humanSize(total);
    const unit = text.slice(text.lastIndexOf(" ") + 1);
    const scale = { B: 1, KiB: 1024, MiB: 1024 * 1024 }[unit] ?? 1;
    const done = Math.min(loaded, total) / scale;
    return `${unit === "MiB" ? done.toFixed(1) : Math.round(done)} of ${text}`;
  }

  const percent = (item: UploadItem): number =>
    item.file.size === 0 ? 0 : Math.min(100, Math.round((item.loaded / item.file.size) * 100));
</script>

{#if rows.length > 0}
  <ul class="queue" data-testid="asset-uploads" aria-label="Uploads">
    {#each rows as item (item.key)}
      {#if item.status === "error"}
        <li class="row error" role="alert" data-testid="asset-upload-error" data-name={item.name}>
          <span class="warn"><AssetIcon name="warn" size={18} /></span>
          <div class="body">
            <div class="fn">{item.name}</div>
            <!-- Odd parts stood in backticks. -->
            <div class="errmsg">
              {#each (item.error ?? "").split("`") as part, at (at)}{#if at % 2 === 1}<code>{part}</code>{:else}{part}{/if}{/each}
            </div>
            <div class="row-actions">
              {#if item.stale !== null}
                <button
                  type="button"
                  class="tk-btn tk-btn-danger tk-btn-sm"
                  data-testid="asset-upload-anyway"
                  onclick={() => queue.replaceAnyway(item)}>Replace anyway</button
                >
                <button
                  type="button"
                  class="tk-btn tk-btn-ghost tk-btn-sm"
                  data-testid="asset-upload-dismiss"
                  onclick={() => queue.dismiss(item)}>Cancel</button
                >
              {:else}
                {#if item.retryable}
                  <button
                    type="button"
                    class="tk-btn tk-btn-secondary tk-btn-sm"
                    data-testid="asset-upload-retry"
                    onclick={() => queue.retry(item)}><AssetIcon name="retry" />Retry</button
                  >
                {/if}
                <button
                  type="button"
                  class="tk-btn tk-btn-ghost tk-btn-sm"
                  data-testid="asset-upload-dismiss"
                  onclick={() => queue.dismiss(item)}>Dismiss</button
                >
              {/if}
            </div>
          </div>
        </li>
      {:else}
        <li class="row" data-testid="asset-upload" data-name={item.name} data-status={item.status}>
          <AssetTile asset={guess(item)} src={preview(item)} faded />
          <div class="body">
            <div class="fn">{item.name}</div>
            <div class="meta">
              {#if item.status === "queued"}
                Queued · {humanSize(item.file.size)}
              {:else}
                {item.replaces ? "Replacing" : "Uploading"} · {progress(item.loaded, item.file.size)}
              {/if}
            </div>
            <div
              class="bar"
              role="progressbar"
              aria-label={`Upload of ${item.name}`}
              aria-valuemin="0"
              aria-valuemax="100"
              aria-valuenow={percent(item)}
            >
              <i style:width={`${percent(item)}%`}></i>
            </div>
          </div>
          <button
            type="button"
            class="tk-iconbtn"
            aria-label={`Cancel upload of ${item.name}`}
            title="Cancel upload"
            data-testid="asset-upload-cancel"
            disabled={item.status === "done"}
            onclick={() => queue.dismiss(item)}
          >
            <AssetIcon name="x" />
          </button>
        </li>
      {/if}
    {/each}
  </ul>
{/if}
{#each clashes as item (item.key)}
  {#if item.clash}
    <div class="dup" role="group" aria-label={`${item.clash.row.filename} already exists`} data-testid="asset-clash">
      <b class="mono">{item.clash.row.filename}</b> already exists here.
      <div class="row-actions">
        <button
          type="button"
          class="tk-btn tk-btn-primary tk-btn-sm"
          data-testid="asset-clash-replace"
          onclick={() => queue.resolveClash(item, "replace")}>Replace as v{item.clash.row.version + 1}</button
        >
        <button
          type="button"
          class="tk-btn tk-btn-secondary tk-btn-sm"
          data-testid="asset-clash-keep"
          onclick={() => queue.resolveClash(item, "keep")}>Keep both ({item.clash.keepName})</button
        >
        <button
          type="button"
          class="tk-btn tk-btn-ghost tk-btn-sm"
          data-testid="asset-clash-skip"
          onclick={() => queue.resolveClash(item, "skip")}>Skip</button
        >
      </div>
    </div>
  {/if}
{/each}

<style>
  .queue {
    display: flex;
    flex-direction: column;
    gap: 2px;
    list-style: none;
    margin: 2px 0 0;
    padding: 0;
  }
  .row {
    align-items: center;
    border-radius: var(--tk-radius);
    display: grid;
    gap: 10px;
    grid-template-columns: 40px minmax(0, 1fr) auto;
    padding: 6px;
  }
  .row.error {
    background: color-mix(in srgb, var(--tk-danger) 7%, transparent);
  }
  .warn {
    align-items: center;
    background: color-mix(in srgb, var(--tk-danger) 8%, var(--tk-surface));
    border: 1px solid color-mix(in srgb, var(--tk-danger) 50%, var(--tk-border));
    border-radius: 5px;
    box-sizing: border-box;
    color: var(--tk-danger);
    display: flex;
    height: 40px;
    justify-content: center;
    width: 40px;
  }
  .body {
    min-width: 0;
  }
  .fn {
    font-size: var(--tk-font-size-sm);
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .errmsg {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-xs);
    overflow-wrap: anywhere;
  }
  code,
  .mono {
    font-family: var(--tk-font-mono);
  }
  .bar {
    background: color-mix(in srgb, var(--tk-text) 10%, transparent);
    border-radius: 2px;
    height: 4px;
    margin-top: 4px;
    overflow: hidden;
  }
  .bar i {
    background: var(--tk-accent);
    border-radius: 2px;
    display: block;
    height: 100%;
  }
  .row-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 4px;
  }
  .row-actions .tk-btn {
    max-width: 100%;
    overflow-wrap: anywhere;
    white-space: normal;
  }
  .dup {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font-size: var(--tk-font-size-sm);
    margin-top: 6px;
    overflow-wrap: anywhere;
    padding: 8px;
  }
  .dup .row-actions {
    margin-top: 6px;
  }
  @media (max-width: 767.98px), (pointer: coarse) {
    .row {
      grid-template-columns: 48px minmax(0, 1fr) auto;
      min-height: 60px;
      padding: 8px 4px;
    }
    .warn {
      height: 48px;
      width: 48px;
    }
    .row-actions .tk-btn {
      min-height: 40px;
    }
  }
</style>
