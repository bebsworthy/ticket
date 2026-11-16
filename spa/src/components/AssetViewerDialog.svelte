<script lang="ts">
  // AssetViewerDialog (TCK-97s7) — THE viewer API: a modal over the page
  // hosting AssetViewer for one of a ticket's assets, with ←/→ across the
  // host's list. Hosts load it with `import()` on first open (a lazy
  // chunk). The Detail page owns one instance (its `?asset=<aid>` query);
  // the assets panel (TCK-sf0w) fills `actions`, markdown embeds
  // (TCK-xfx1) reuse it as is.
  //
  // A Bits UI Dialog (as ShortcutHelp): focus trap, Esc and outside-press
  // dismissal. `onClose` is the host's: it restores focus to its opener.
  // Content renders inline (no portal), so test-scoped queries see it.
  import { Dialog } from "bits-ui";
  import type { Snippet } from "svelte";
  import { assetBytesUrl, assetDownloadUrl } from "../api/assets.ts";
  import type { AssetRow } from "../api/types.ts";
  import { hasSourceView, humanSize, KIND_META, kindShort } from "../lib/assetKind.ts";
  import AssetViewer from "./AssetViewer.svelte";

  let {
    ticketId,
    assets,
    index = $bindable(),
    assetUrls,
    scheme,
    onClose,
    actions,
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
        if (!next) onClose();
      }}
    >
      <Dialog.Content
        class="av-overlay"
        data-testid="asset-viewer"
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
            <span class="av-badge" data-kind={asset.kind} title={KIND_META[asset.kind].label}>{kindShort(asset)}</span>
            <div class="av-title">
              <Dialog.Title class="av-fn" data-testid="asset-viewer-title">{asset.filename}</Dialog.Title>
              <p class="av-meta" data-testid="asset-viewer-meta">
                {#if asset.caption}<span class="av-caption">{asset.caption}</span>{" · "}{/if}{KIND_META[asset.kind].label}
                · {humanSize(asset.size)} · <span data-testid="asset-viewer-pos">{index + 1} of {assets.length}</span>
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
              <a
                class="tk-btn tk-btn-ghost tk-btn-sm"
                href={url}
                target="_blank"
                rel="noopener noreferrer"
                referrerpolicy="no-referrer"
                data-testid="asset-viewer-open">Open in new tab</a
              >
              <a
                class="tk-btn tk-btn-ghost tk-btn-sm"
                href={assetDownloadUrl(url)}
                download={asset.filename}
                referrerpolicy="no-referrer"
                data-testid="asset-viewer-download">Download</a
              >
              {#if actions}{@render actions(asset)}{/if}
              <Dialog.Close class="tk-btn tk-btn-ghost tk-btn-sm av-close" aria-label="Close (Esc)" data-testid="asset-viewer-close"
                >✕</Dialog.Close
              >
            </div>
          </header>
          <div class="av-body">
            {#key asset.id}
              <AssetViewer {ticketId} {asset} {assetUrls} {scheme} {view} />
            {/key}
            {#if assets.length > 1}
              <button
                type="button"
                class="av-nav av-prev"
                aria-label="Previous asset (←)"
                data-testid="asset-viewer-prev"
                disabled={!hasPrev}
                onclick={() => step(-1)}>‹</button
              >
              <button
                type="button"
                class="av-nav av-next"
                aria-label="Next asset (→)"
                data-testid="asset-viewer-next"
                disabled={!hasNext}
                onclick={() => step(1)}>›</button
              >
            {/if}
          </div>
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
    gap: var(--tk-space-1) var(--tk-space-3);
    padding: var(--tk-space-2) var(--tk-space-2) var(--tk-space-2) var(--tk-space-3);
  }
  .av-badge {
    background: color-mix(in srgb, var(--tk-accent) 14%, transparent);
    border-radius: 4px;
    color: var(--tk-accent);
    flex: none;
    font: 600 10px/1.6 var(--tk-font-mono);
    padding: 0 6px;
  }
  .av-title {
    flex: 1 1 12rem;
    min-width: 0;
  }
  .av-title :global(.av-fn) {
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size);
    font-weight: 600;
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .av-meta {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .av-caption {
    color: var(--tk-text);
  }
  .av-dialog:focus {
    outline: none;
  }
  .av-tools a {
    text-decoration: none;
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
    box-shadow: 0 1px 4px rgb(0 0 0 / 25%);
    color: var(--tk-text);
    cursor: pointer;
    display: grid;
    font-size: 20px;
    height: 34px;
    line-height: 1;
    padding: 0 0 3px;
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
  @media (max-width: 48rem) {
    .anchored :global(.av-overlay) {
      padding: 0;
    }
    .av-dialog {
      border: 0;
      border-radius: 0;
    }
  }
</style>
