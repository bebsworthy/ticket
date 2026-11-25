<script lang="ts">
  // AssetViewerDialog (TCK-97s7) — THE viewer API: a modal over the page
  // hosting AssetViewer for one of a ticket's assets, with ←/→ across the
  // host's list. Hosts load it with `import()` on first open (a lazy
  // chunk). The Detail page owns one instance (its `?asset=<aid>` query);
  // the assets panel (TCK-sf0w) fills `actions` and `caption`, markdown
  // embeds (TCK-xfx1) open it there, and through AssetViewerHost on the
  // question surfaces.
  //
  // A Bits UI Dialog (as ShortcutHelp): focus trap, Esc and outside-press
  // dismissal. `onClose` is the host's: it restores focus to its opener.
  // Content renders inline (no portal), so test-scoped queries see it.
  import { Dialog } from "bits-ui";
  import type { Snippet } from "svelte";
  import { assetBytesUrl, assetDownloadUrl } from "../api/assets.ts";
  import type { AssetRow } from "../api/types.ts";
  import { hasSourceView, humanSize, kindColor, KIND_META, kindShort } from "../lib/assetKind.ts";
  import { absoluteStamp, ageAgo } from "../lib/questions.ts";
  import AssetIcon from "./assets/AssetIcon.svelte";
  import AssetViewer from "./AssetViewer.svelte";

  let {
    ticketId,
    assets,
    index = $bindable(),
    assetUrls,
    scheme,
    onClose,
    actions,
    caption,
  }: {
    ticketId: string;
    /** The ticket's live assets, in the host's order. */
    assets: AssetRow[];
    /** The shown asset; ←/→ move it (no wrapping). */
    index: number;
    assetUrls: Map<string, string>;
    scheme: "light" | "dark";
    /** Esc, the close button or an outside press; the host restores focus. */
    onClose: () => void;
    /** Extra header buttons (TCK-sf0w's row actions). */
    actions?: Snippet<[AssetRow]>;
    /** The footer's caption, in place of the plain text (TCK-sf0w). */
    caption?: Snippet<[AssetRow]>;
  } = $props();

  let dialogEl: HTMLElement | undefined = $state();
  const asset = $derived(assets[Math.min(Math.max(index, 0), assets.length - 1)]);
  let view = $state<"rendered" | "source">("rendered");
  // A step to another asset starts on its rendered view.
  $effect(() => {
    void asset?.id;
    view = "rendered";
  });

  const url = $derived(asset ? (assetUrls.get(asset.filename) ?? assetBytesUrl(ticketId, asset.id)) : "");
  const hasPrev = $derived(index > 0);
  const hasNext = $derived(index < assets.length - 1);

  // Bits leaves the outside-press listener of a dialog closed within a frame
  // or two of its opening on the document. It hears the press that opens the
  // next viewer: a viewer that is gone closes nothing.
  let gone = false;
  $effect(() => () => {
    gone = true;
  });

  function step(delta: number): void {
    const next = index + delta;
    if (next < 0 || next >= assets.length) return;
    index = next;
  }

  function onKeydown(event: KeyboardEvent): void {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    const target = event.target as Element | null;
    if (target?.closest?.('input, textarea, select, [contenteditable]:not([contenteditable="false"])')) return;
    event.preventDefault();
    step(event.key === "ArrowLeft" ? -1 : 1);
  }
</script>

{#if asset}
  <div class="anchored">
    <Dialog.Root
      open
      onOpenChange={(next) => {
        if (!next && !gone) onClose();
      }}
    >
      <Dialog.Content
        class="av-overlay"
        data-testid="asset-viewer"
        data-own-keys
        aria-label={`${asset.filename} preview`}
        onOpenAutoFocus={(event) => {
          // Focus the dialog itself, not its first link: ←/→ work at
          // once and no focus ring lands on "Open in new tab".
          event.preventDefault();
          dialogEl?.focus({ preventScroll: true });
        }}
        onkeydown={onKeydown}
        onclick={(event) => {
          if (event.target === event.currentTarget) onClose();
        }}
      >
        <div class="av-dialog" data-testid="asset-viewer-dialog" data-asset={asset.id} tabindex="-1" bind:this={dialogEl}>
          <header class="av-head">
            <span class="av-badge" data-kind={asset.kind} style:--kc={kindColor(asset.kind)} title={KIND_META[asset.kind].label}
              >{kindShort(asset)}</span
            >
            <div class="av-title">
              <div class="av-name">
                <Dialog.Title class="av-fn" data-testid="asset-viewer-title">{asset.filename}</Dialog.Title>
                {#if asset.version > 1}<span class="av-ver" data-testid="asset-viewer-version">v{asset.version}</span>{/if}
              </div>
              <p class="av-meta" data-testid="asset-viewer-meta">
                {humanSize(asset.size)} · <span title={absoluteStamp(asset.updated_at)}
                  >{asset.version > 1 ? "replaced" : "added"} {ageAgo(asset.version > 1 ? asset.updated_at : asset.created_at)}</span
                >
                · {asset.id}
              </p>
            </div>
            <div class="av-tools">
              {#if hasSourceView(asset.kind)}
                <div class="av-seg" role="group" aria-label="view">
                  <button
                    type="button"
                    aria-pressed={view === "rendered"}
                    data-testid="asset-viewer-rendered"
                    onclick={() => (view = "rendered")}>Rendered</button
                  >
                  <button
                    type="button"
                    aria-pressed={view === "source"}
                    data-testid="asset-viewer-source"
                    onclick={() => (view = "source")}>Source</button
                  >
                </div>
              {/if}
              {#if actions}{@render actions(asset)}{/if}
              <a
                class="tk-iconbtn"
                href={assetDownloadUrl(url)}
                download={asset.filename}
                referrerpolicy="no-referrer"
                aria-label="Download"
                title="Download"
                data-testid="asset-viewer-download"><AssetIcon name="down" /></a
              >
              <a
                class="tk-iconbtn"
                href={url}
                target="_blank"
                rel="noopener noreferrer"
                referrerpolicy="no-referrer"
                aria-label="Open in new tab"
                title="Open in new tab"
                data-testid="asset-viewer-open"><AssetIcon name="open" /></a
              >
              <Dialog.Close class="tk-iconbtn" aria-label="Close (Esc)" title="Close (Esc)" data-testid="asset-viewer-close"
                ><AssetIcon name="x" /></Dialog.Close
              >
            </div>
          </header>
          <div class="av-body">
            {#key asset.id}
              <AssetViewer
                file={asset}
                {url}
                contentKey={`${ticketId}/${asset.id}@${asset.sha256}`}
                {assetUrls}
                {scheme}
                {view}
              />
            {/key}
            {#if assets.length > 1}
              <button
                type="button"
                class="av-nav av-prev"
                aria-label="Previous asset (←)"
                data-testid="asset-viewer-prev"
                disabled={!hasPrev}
                onclick={() => step(-1)}><AssetIcon name="left" /></button
              >
              <button
                type="button"
                class="av-nav av-next"
                aria-label="Next asset (→)"
                data-testid="asset-viewer-next"
                disabled={!hasNext}
                onclick={() => step(1)}><AssetIcon name="right" /></button
              >
            {/if}
          </div>
          <footer class="av-foot">
            {#if caption}
              {@render caption(asset)}
            {:else}
              <span class="av-caption" data-testid="asset-viewer-caption">{asset.caption ?? ""}</span>
            {/if}
            <span class="av-pos" data-testid="asset-viewer-pos">{index + 1} of {assets.length}</span>
          </footer>
        </div>
      </Dialog.Content>
    </Dialog.Root>
  </div>
{/if}

<style>
  .anchored {
    display: contents;
  }
  .anchored :global(.av-overlay) {
    background: rgb(0 0 0 / 55%);
    display: grid;
    inset: 0;
    padding: var(--tk-space-5);
    place-items: center;
    position: fixed;
    z-index: 400;
  }
  .av-dialog {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: 10px;
    box-shadow: var(--tk-shadow-pop, 0 12px 32px rgb(0 0 0 / 18%));
    display: flex;
    flex-direction: column;
    height: 100%;
    max-width: 100%;
    min-height: 0;
    overflow: hidden;
    width: min(1100px, 100%);
  }
  .av-head {
    align-items: center;
    border-bottom: 1px solid var(--tk-border);
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1) 10px;
    padding: 8px 10px 8px 14px;
  }
  .av-badge {
    background: color-mix(in srgb, var(--kc) 14%, transparent);
    border-radius: 4px;
    color: var(--kc);
    flex: none;
    font: 600 10px/1.6 var(--tk-font-mono);
    padding: 0 6px;
  }
  .av-title {
    flex: 1 1 12rem;
    min-width: 0;
  }
  .av-name {
    align-items: center;
    display: flex;
    gap: 6px;
    min-width: 0;
  }
  .av-name :global(.av-fn) {
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size);
    font-weight: 600;
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .av-ver {
    border: 1px solid var(--tk-border);
    border-radius: 999px;
    color: var(--tk-text-muted);
    flex: none;
    font: 500 10px/1.5 var(--tk-font-mono);
    padding: 0 5px;
  }
  .av-meta {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .av-foot {
    align-items: center;
    border-top: 1px solid var(--tk-border);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: 10px;
    padding: 7px 14px;
  }
  .av-caption {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .av-pos {
    color: var(--tk-text-muted);
    flex: none;
    font-size: var(--tk-font-size-xs);
  }
  .av-dialog:focus {
    outline: none;
  }
  .av-tools {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1);
  }
  .av-seg {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: inline-flex;
    overflow: hidden;
  }
  .av-seg button {
    background: var(--tk-surface);
    border: 0;
    color: var(--tk-text-muted);
    cursor: pointer;
    font-size: var(--tk-font-size-xs);
    padding: 2px 8px;
  }
  .av-seg button[aria-pressed="true"] {
    background: color-mix(in srgb, var(--tk-accent) 14%, var(--tk-surface));
    color: var(--tk-text);
  }
  .av-body {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    position: relative;
  }
  .av-nav {
    align-items: center;
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: 50%;
    box-shadow: var(--tk-shadow-pop);
    color: var(--tk-text);
    cursor: pointer;
    display: grid;
    height: 34px;
    padding: 0;
    place-items: center;
    position: absolute;
    top: 50%;
    transform: translateY(-50%);
    width: 34px;
  }
  .av-nav:disabled {
    display: none;
  }
  .av-prev {
    left: 6px;
  }
  .av-next {
    right: 6px;
  }
  @media (max-width: 767.98px), (pointer: coarse) {
    .av-dialog :global(.tk-btn),
    .av-seg button {
      min-height: 40px;
    }
    .av-nav {
      height: 40px;
      width: 40px;
    }
  }
  @media (max-width: 48rem) {
    .av-tools {
      justify-content: flex-end;
      margin-left: auto;
    }
    .anchored :global(.av-overlay) {
      padding: 0;
    }
    .av-dialog {
      border: 0;
      border-radius: 0;
    }
  }
</style>
