<script lang="ts">
  // AssetsPanel (TCK-0088) — the Detail sidebar's asset grid: thumbnails
  // for raster images, icon rows for everything else; upload
  // via button or drag-and-drop (paste rides the Detail pane, so it works
  // while the editor has focus); per-asset copy-markdown (the server's
  // canonical relative reference, TCK-4wqq — `![caption](assets/<file>)`
  // for images, a link otherwise — which the markdown
  // renderer rewrites to the byte route), inline caption edit, and delete
  // with confirm. TCK-97s7: every row opens the host's asset viewer
  // (`onOpen` — Detail's `openAsset`, the `?asset=` query); thumbnails
  // stay raster-only, every other kind shows its tile text.
  //
  // Every mutation invalidates the owning ticket's query family, so the
  // SSE `asset` events (TCK-0087) and local writes converge on the same
  // refetch.
  //
  // TCK-c04z: `readonly` (a soft-deleted ticket) keeps thumbnails, the
  // viewer, download and Copy md; no upload, drop, caption edit or remove.

  import { invalidate } from "../state/queries.svelte.ts";
  import {
    assetBytesUrl,
    assetDelete,
    assetSetCaption,
    assetUpload,
  } from "../api/assets.ts";
  import type { AssetRow } from "../api/types.ts";
  import { ApiError } from "../api/envelope.ts";
  import { assetReference } from "../lib/assetRefs.ts";
  import { humanSize, KIND_META, kindShort } from "../lib/assetKind.ts";

  let {
    id,
    assets = [],
    onToast = (_text: string) => {},
    readonly = false,
    onOpen = (_aid: string) => {},
  }: {
    /** The ticket id — mutations post against it. */
    id: string;
    /** The task payload's assets array (metadata; bytes stream separately). */
    assets?: AssetRow[];
    onToast?: (text: string) => void;
    /** TCK-c04z: a deleted ticket — view and download only. */
    readonly?: boolean;
    /** TCK-97s7: open the viewer on this asset (the host owns the dialog). */
    onOpen?: (aid: string) => void;
  } = $props();

  let uploading = $state(false);
  let dropTarget = $state(false);
  let captionFor: string | null = $state(null);
  let captionDraft = $state("");
  let fileInput: HTMLInputElement | undefined = $state();

  const refreshed = () => invalidate(`/api/tasks/${id}`);

  /** Raster images get a thumbnail (TCK-4wqq: the server's `kind`). */
  const isImage = (asset: AssetRow): boolean => asset.kind === "image";

  async function upload(files: FileList | File[]): Promise<void> {
    if (readonly) return;
    uploading = true;
    try {
      for (const file of Array.from(files)) {
        await assetUpload(id, file, file.name, undefined);
      }
      refreshed();
    } catch (cause) {
      onToast(cause instanceof ApiError ? cause.message : `upload failed: ${String(cause)}`);
    } finally {
      uploading = false;
    }
  }

  function onDrop(event: DragEvent): void {
    event.preventDefault();
    dropTarget = false;
    if (readonly) return;
    if (event.dataTransfer?.files?.length) void upload(event.dataTransfer.files);
  }

  async function copyMarkdown(asset: AssetRow): Promise<void> {
    try {
      await navigator.clipboard.writeText(assetReference(asset));
      onToast(`copied: ${assetReference(asset)}`);
    } catch {
      onToast("clipboard denied — select the reference text manually");
    }
  }

  async function saveCaption(asset: AssetRow): Promise<void> {
    const next = captionDraft.trim();
    captionFor = null;
    try {
      await assetSetCaption(id, asset.id, next === "" ? null : next);
      refreshed();
    } catch (cause) {
      onToast(cause instanceof ApiError ? cause.message : `caption failed: ${String(cause)}`);
    }
  }

  let confirmRemoveId: string | null = $state(null);
  async function doRemove(asset: AssetRow): Promise<void> {
    confirmRemoveId = null;
    try {
      await assetDelete(id, asset.id);
      refreshed();
    } catch (cause) {
      onToast(cause instanceof ApiError ? cause.message : `remove failed: ${String(cause)}`);
    }
  }

  // A delete arriving mid-edit drops the open caption form / remove confirm.
  $effect(() => {
    if (readonly) {
      captionFor = null;
      confirmRemoveId = null;
      dropTarget = false;
    }
  });
</script>

<section
  class="assets"
  data-testid="assets-panel"
  aria-label="assets"
  class:drop={dropTarget}
  ondragover={(event) => {
    if (readonly) return;
    event.preventDefault();
    dropTarget = true;
  }}
  ondragleave={() => (dropTarget = false)}
  ondrop={onDrop}
>
  <!-- TCK-0101: the section label (tokens.css) — the same heading as
       Metadata / Links / Similar, no longer a bigger, bolder outlier. -->
  <h2 class="tk-section-label">
    Assets
    {#if !readonly}
      <button
        type="button"
        class="tk-btn tk-btn-secondary tk-btn-sm"
        data-testid="asset-add"
        disabled={uploading}
        onclick={() => fileInput?.click()}
      >
        {uploading ? "Uploading…" : "+ Add"}
      </button>
      <input
        bind:this={fileInput}
        data-testid="asset-add-input"
        type="file"
        multiple
        hidden
        onchange={(event) => {
          const files = event.currentTarget.files;
          if (files?.length) void upload(files);
          event.currentTarget.value = "";
        }}
      />
    {/if}
  </h2>

  {#if assets.length === 0}
    <p class="invite">{readonly ? "No assets" : "No assets yet — + Add, drop a file here, or paste a screenshot"}</p>
  {:else}
    <ul class="grid" data-testid="asset-grid">
      {#each assets as asset (asset.id)}
        <li data-testid={`asset-${asset.id}`}>
          {#if isImage(asset)}
            <button
              type="button"
              class="thumb"
              title={`${asset.filename} · ${humanSize(asset.size)}`}
              data-testid={`asset-open-${asset.id}`}
              onclick={() => onOpen(asset.id)}
            >
              <img src={assetBytesUrl(id, asset.id)} alt={asset.caption ?? asset.filename} loading="lazy" referrerpolicy="no-referrer" />
            </button>
          {:else}
            <button
              type="button"
              class="file"
              title={`${asset.filename} · ${KIND_META[asset.kind].label} · ${humanSize(asset.size)}`}
              data-testid={`asset-open-${asset.id}`}
              data-kind={asset.kind}
              onclick={() => onOpen(asset.id)}
            >
              <span class="glyph mono" aria-hidden="true">{kindShort(asset)}</span>
              <span class="fname">{asset.filename}</span>
            </button>
          {/if}
          <p class="meta mono" title={asset.sha256}>
            {asset.filename} · {humanSize(asset.size)} · {asset.sha256.slice(0, 8)}
          </p>
          {#if captionFor === asset.id && !readonly}
            <form
              class="caption-edit"
              onsubmit={(event) => {
                event.preventDefault();
                void saveCaption(asset);
              }}
            >
              <input
                data-testid={`asset-caption-input-${asset.id}`}
                value={asset.caption ?? ""}
                oninput={(event) => (captionDraft = event.currentTarget.value)}
                onkeydown={(event) => {
                  if (event.key === "Escape") captionFor = null;
                }}
              />
              <button type="submit" class="tk-btn tk-btn-secondary tk-btn-sm">Save</button>
            </form>
          {:else}
            <p class="caption" data-testid={`asset-caption-${asset.id}`}>
              {#if asset.caption}
                {asset.caption}
              {:else if !readonly}
                <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" onclick={() => { captionFor = asset.id; captionDraft = ""; }}>
                  Add caption
                </button>
              {/if}
            </p>
          {/if}
          <p class="actions">
            {#if asset.caption && !readonly}
              <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" onclick={() => { captionFor = asset.id; captionDraft = asset.caption ?? ""; }}>
                Caption
              </button>
            {/if}
            <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" data-testid={`asset-copy-${asset.id}`} onclick={() => void copyMarkdown(asset)}>
              Copy md
            </button>
            {#if readonly}
              <!-- TCK-c04z: no remove on a deleted ticket. -->
            {:else if confirmRemoveId === asset.id}
              <span class="confirm">
                Remove?
                <button
                  type="button"
                  class="tk-btn tk-btn-danger tk-btn-sm"
                  data-testid={`asset-remove-confirm-${asset.id}`}
                  onclick={() => void doRemove(asset)}
                >
                  Yes
                </button>
                <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" onclick={() => (confirmRemoveId = null)}>No</button>
              </span>
            {:else}
              <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" data-testid={`asset-remove-${asset.id}`} onclick={() => (confirmRemoveId = asset.id)}>
                Remove
              </button>
            {/if}
          </p>
        </li>
      {/each}
    </ul>
  {/if}
</section>


<style>
  .assets {
    border-top: 1px solid var(--tk-border);
    padding-top: 0.6rem;
    margin-top: 0.9rem;
  }
  .assets.drop {
    outline: 2px dashed var(--tk-accent, #888);
    outline-offset: 4px;
  }
  /* TCK-0101: heading type is .tk-section-label; the + Add rides the
     row (justify like the Links heading). */
  h2 {
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
    justify-content: space-between;
  }
  .invite {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-2) 0 0;
  }
  .grid {
    list-style: none;
    margin: 0.4rem 0 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(120px, 1fr));
    gap: 0.6rem;
  }
  li {
    font-size: var(--tk-font-size-sm);
  }
  .thumb {
    display: block;
    width: 100%;
    border: 0;
    padding: 0;
    background: none;
    cursor: pointer;
  }
  .thumb img {
    width: 100%;
    height: 72px;
    object-fit: cover;
    border-radius: 4px;
    display: block;
    background: var(--tk-bg, #222);
  }
  .file {
    align-items: center;
    background: color-mix(in srgb, var(--tk-text) 4%, transparent);
    border: 1px solid var(--tk-border);
    border-radius: 4px;
    color: var(--tk-text);
    cursor: pointer;
    display: flex;
    font: inherit;
    gap: 0.4rem;
    min-height: 72px;
    padding: 0 var(--tk-space-2);
    text-align: left;
    width: 100%;
    word-break: break-all;
  }
  .file:hover {
    border-color: var(--tk-accent);
  }
  .glyph {
    background: color-mix(in srgb, var(--tk-accent) 14%, transparent);
    border-radius: 3px;
    color: var(--tk-accent);
    flex: none;
    font-weight: 600;
    padding: 0 4px;
  }
  .meta,
  .caption {
    margin: 0.15rem 0 0;
    word-break: break-all;
  }
  .caption {
    opacity: 0.85;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1);
    margin: 0.15rem 0 0;
  }
  /* TCK-0101: the per-asset actions are .tk-btn-ghost/.tk-btn-danger
     small buttons (tokens.css); the ghost's own padding replaces the old
     underlined bare-text skin. */
  .confirm {
    align-items: center;
    display: inline-flex;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-1);
  }
  .mono {
    /* TCK-0101: was the undefined --tk-mono (always the fallback). */
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
  }
</style>
