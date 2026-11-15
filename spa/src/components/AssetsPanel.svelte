<script lang="ts">
  // AssetsPanel (TCK-0088) — the Detail sidebar's asset grid: thumbnails
  // for the inline-eligible mimes, icon rows for everything else; upload
  // via button or drag-and-drop (paste rides the Detail pane, so it works
  // while the editor has focus); per-asset copy-markdown (the canonical
  // relative reference — `![caption](assets/<file>)` — which the markdown
  // renderer rewrites to the byte route), inline caption edit, and delete
  // with confirm. The lightbox is hand-rolled (no new dependency — the
  // bundle budget is a CI gate).
  //
  // Every mutation invalidates the owning ticket's query family, so the
  // SSE `asset` events (TCK-0087) and local writes converge on the same
  // refetch.
  //
  // TCK-c04z: `readonly` (a soft-deleted ticket) keeps thumbnails, the
  // lightbox, download and Copy md; no upload, drop, caption edit or remove.

  import { invalidate } from "../state/queries.svelte.ts";
  import {
    assetBytesUrl,
    assetDelete,
    assetSetCaption,
    assetUpload,
  } from "../api/assets.ts";
  import type { AssetRow } from "../api/types.ts";
  import { ApiError } from "../api/envelope.ts";

  let {
    id,
    assets = [],
    onToast = (_text: string) => {},
    readonly = false,
  }: {
    /** The ticket id — mutations post against it. */
    id: string;
    /** The task payload's assets array (metadata; bytes stream separately). */
    assets?: AssetRow[];
    onToast?: (text: string) => void;
    /** TCK-c04z: a deleted ticket — view and download only. */
    readonly?: boolean;
  } = $props();

  /** The inline-allowlist mimes (SPEC §5.3 — mirrors the server's gate). */
  const INLINE = new Set([
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "application/pdf",
  ]);

  let uploading = $state(false);
  let dropTarget = $state(false);
  let captionFor: string | null = $state(null);
  let captionDraft = $state("");
  let lightbox: AssetRow | null = $state(null);
  let fileInput: HTMLInputElement | undefined = $state();

  const refreshed = () => invalidate(`/api/tasks/${id}`);

  function humanSize(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    const kib = bytes / 1024;
    if (kib < 1024) return `${kib.toFixed(1)} KiB`;
    return `${(kib / 1024).toFixed(1)} MiB`;
  }

  const isImage = (asset: AssetRow): boolean => asset.mime.startsWith("image/") && INLINE.has(asset.mime);

  /** The canonical in-document reference (renders on GitHub AND in-SPA). */
  const reference = (asset: AssetRow): string =>
    `![${asset.caption ?? asset.filename}](assets/${asset.filename})`;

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
      await navigator.clipboard.writeText(reference(asset));
      onToast(`copied: ${reference(asset)}`);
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

  function onLightboxKey(event: KeyboardEvent): void {
    if (lightbox === null) return;
    if (event.key === "Escape") lightbox = null;
  }
</script>

<svelte:window onkeydown={onLightboxKey} />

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
              class="thumb"
              title={`${asset.filename} · ${humanSize(asset.size)}`}
              onclick={() => (lightbox = asset)}
            >
              <img src={assetBytesUrl(id, asset.id)} alt={asset.caption ?? asset.filename} loading="lazy" />
            </button>
          {:else}
            <a
              class="file"
              href={assetBytesUrl(id, asset.id)}
              target="_blank"
              rel="noopener"
              title="download"
            >
              <span class="glyph" aria-hidden="true">▸</span>
              <span class="fname">{asset.filename}</span>
            </a>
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

{#if lightbox}
  <div
    class="lightbox"
    role="dialog"
    aria-modal="true"
    aria-label={`${lightbox.filename} preview`}
    tabindex="-1"
    data-testid="asset-lightbox"
    onclick={(event) => {
      if (event.currentTarget === event.target) lightbox = null;
    }}
    onkeydown={(event) => {
      if (event.key === "Enter" || event.key === "Escape") lightbox = null;
    }}
  >
    <img src={assetBytesUrl(id, lightbox.id)} alt={lightbox.caption ?? lightbox.filename} />
    <p class="lb-meta mono">{lightbox.filename} · {lightbox.mime} · {humanSize(lightbox.size)}</p>
    <a class="lb-open" href={assetBytesUrl(id, lightbox.id)} target="_blank" rel="noopener">Open in new tab</a>
  </div>
{/if}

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
    cursor: zoom-in;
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
    display: flex;
    gap: 0.3rem;
    align-items: baseline;
    min-height: 72px;
    align-items: center;
    word-break: break-all;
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
  .lightbox {
    position: fixed;
    inset: 0;
    background: rgb(0 0 0 / 78%);
    display: grid;
    place-items: center;
    z-index: 60;
    cursor: zoom-out;
  }
  .lightbox img {
    max-width: 92vw;
    max-height: 82vh;
    display: block;
  }
  .lb-meta {
    color: #eee;
    margin-top: 0.5rem;
  }
  .lb-open {
    color: #9cf;
    margin-top: 0.25rem;
  }
</style>
