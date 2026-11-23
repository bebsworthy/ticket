<script lang="ts">
  // AssetPicker (TCK-xfx1) — the "Asset" button of a markdown textarea: a
  // popover (a bottom sheet on a phone) with the ticket's assets, newest
  // first. Typing filters, ↑/↓ and Enter insert the reference at the
  // textarea's caret, Esc hands the focus back to it. "Upload…" attaches a
  // file and inserts it like a paste. The content is portalled: the
  // textareas live in scrollers and in popovers of their own.
  import { Popover } from "bits-ui";
  import { tick, untrack } from "svelte";
  import { assetList } from "../api/assets.ts";
  import type { AssetRow } from "../api/types.ts";
  import { embedsAsImage, kindOf } from "../lib/assetKind.ts";
  import { removals } from "../lib/assetRemoval.svelte.ts";
  import { assetUrlMap } from "../lib/assetUrls.ts";
  import { compact } from "../lib/compact.svelte.ts";
  import { ownKeys } from "../lib/ownKeys.ts";
  import { attachFiles, insertReference, referenceFor, selectedText, type InsertSurface } from "../lib/textInsert.ts";
  import AssetIcon from "./assets/AssetIcon.svelte";
  import AssetTile from "./assets/AssetTile.svelte";

  let { surface, testid }: { surface: InsertSurface; testid: string } = $props();

  const uid = $props.id();
  let open = $state(false);
  let filter = $state("");
  let active = $state(0);
  let assets = $state.raw<AssetRow[] | null>(null);
  let failure = $state<string | null>(null);
  let filterInput: HTMLInputElement | null = $state(null);
  let fileInput: HTMLInputElement | null = $state(null);
  let contentEl: HTMLElement | null = $state(null);
  let backToText = false;

  const rows = $derived(
    (assets ?? [])
      .filter((row) => row.deleted_at === null && !removals.has(surface.code, surface.ticket, row.id))
      .sort((a, b) => b.created_at.localeCompare(a.created_at)),
  );
  const urls = $derived(assetUrlMap(surface.ticket, surface.code, rows));
  const shown = $derived.by(() => {
    const needle = filter.trim().toLowerCase();
    return rows.filter((row) => `${row.filename}\n${row.caption ?? ""}`.toLowerCase().includes(needle));
  });
  const activeRow = $derived(shown[active]);
  const activeId = $derived(activeRow && `${uid}-${activeRow.id}`);

  // Each opening lists afresh, in the ticket's own project.
  $effect(() => {
    if (!open) return;
    filter = "";
    active = 0;
    assets = failure = null;
    backToText = false;
    let current = true;
    const { ticket, code } = untrack(() => surface);
    assetList(ticket, code).then(
      (data) => {
        if (current) assets = data.assets;
      },
      (cause: unknown) => {
        if (current) failure = cause instanceof Error ? cause.message : String(cause);
      },
    );
    return () => {
      current = false;
    };
  });

  // Focused here (preventScroll), as AssetMenu, not by the scope's open
  // autofocus; a phone keeps its keyboard down until the filter is tapped.
  $effect(() => {
    const field = filterInput;
    if (field && !untrack(() => compact.current)) queueMicrotask(() => field.focus({ preventScroll: true }));
  });

  $effect(() => {
    if (activeId === undefined) return;
    contentEl?.querySelector(`#${CSS.escape(activeId)}`)?.scrollIntoView?.({ block: "nearest" });
  });

  async function pick(row: AssetRow): Promise<void> {
    open = false;
    await tick();
    const area = surface.area();
    if (area !== null) insertReference(area, referenceFor(row, selectedText(area)), surface.write);
  }

  async function upload(input: HTMLInputElement): Promise<void> {
    const files = Array.from(input.files ?? []);
    input.value = "";
    open = false;
    await tick();
    const area = surface.area();
    if (files.length > 0 && area !== null) attachFiles(files, area, surface);
  }

  function onFilterKeydown(event: KeyboardEvent): void {
    if (event.isComposing) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (shown.length === 0) return;
      active = (active + (event.key === "ArrowDown" ? 1 : shown.length - 1)) % shown.length;
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (activeRow !== undefined) void pick(activeRow);
    }
  }

  function onCloseAutoFocus(event: Event): void {
    event.preventDefault();
    if (backToText) surface.area()?.focus({ preventScroll: true });
  }
</script>

{#snippet body()}
  <div class="head">
    <input
      bind:this={filterInput}
      class="filter"
      type="text"
      role="combobox"
      aria-expanded="true"
      aria-autocomplete="list"
      aria-controls={`${uid}-list`}
      aria-activedescendant={activeId}
      aria-label="Filter assets"
      placeholder="Filter assets"
      autocomplete="off"
      spellcheck="false"
      data-testid="asset-picker-filter"
      value={filter}
      oninput={(event) => {
        filter = event.currentTarget.value;
        active = 0;
      }}
      onkeydown={onFilterKeydown}
    />
    <button
      type="button"
      class="tk-btn tk-btn-secondary"
      data-testid="asset-picker-upload"
      onclick={() => fileInput?.click()}><AssetIcon name="up" />Upload…</button
    >
  </div>
  {#if shown.length > 0}
    <ul class="list" role="listbox" id={`${uid}-list`} aria-label="Assets">
      {#each shown as row, i (row.id)}
        <!-- The filter has the keys (aria-activedescendant). -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <li
          class="option"
          class:active={i === active}
          role="option"
          aria-selected={i === active}
          id={`${uid}-${row.id}`}
          data-testid={`asset-picker-option-${row.id}`}
          onpointermove={() => (active = i)}
          onclick={() => void pick(row)}
        >
          <AssetTile asset={row} src={embedsAsImage(kindOf(row)) ? (urls.get(row.filename) ?? null) : null} />
          <span class="text">
            <span class="name">{row.filename}</span>
            {#if row.caption}<span class="caption">{row.caption}</span>{/if}
          </span>
        </li>
      {/each}
    </ul>
  {:else if failure !== null}
    <p class="none" data-testid="asset-picker-error">Could not load the assets: {failure}</p>
  {:else if assets !== null}
    <p class="none" data-testid="asset-picker-none">
      {rows.length === 0 ? "No assets yet. Upload a file, or paste one into the text." : "No asset matches."}
    </p>
  {/if}
{/snippet}

<Popover.Root bind:open>
  <Popover.Trigger
    type="button"
    class="tk-btn tk-btn-secondary asset-picker-trigger"
    title="Insert an asset"
    data-testid={testid}
    data-own-keys
  >
    <AssetIcon name="file" />Asset
  </Popover.Trigger>
  {#if open}
    <Popover.Portal>
      {#if compact.current}
        <div class="tk-sheet-scrim"></div>
        <Popover.ContentStatic
          class="tk-sheet asset-picker asset-picker-sheet"
          bind:ref={contentEl}
          data-own-keys
          data-sheet
          data-testid="asset-picker"
          aria-label="Insert an asset"
          onkeydown={ownKeys}
          onEscapeKeydown={() => (backToText = true)}
          onOpenAutoFocus={(event: Event) => event.preventDefault()}
          {onCloseAutoFocus}
        >
          {@render body()}
        </Popover.ContentStatic>
      {:else}
        <Popover.Content
          class="asset-picker"
          bind:ref={contentEl}
          align="start"
          side="bottom"
          sideOffset={4}
          collisionPadding={8}
          strategy="fixed"
          trapFocus={false}
          data-own-keys
          data-testid="asset-picker"
          aria-label="Insert an asset"
          onkeydown={ownKeys}
          onEscapeKeydown={() => (backToText = true)}
          onOpenAutoFocus={(event: Event) => event.preventDefault()}
          {onCloseAutoFocus}
        >
          {@render body()}
        </Popover.Content>
      {/if}
    </Popover.Portal>
  {/if}
</Popover.Root>
<!-- Outside the popover: it outlives it while the file dialog is up. -->
<input
  bind:this={fileInput}
  type="file"
  multiple
  hidden
  data-testid="asset-picker-input"
  onchange={(event) => void upload(event.currentTarget)}
/>

<style>
  /* Bits renders the content, in a portal: no scope hash reaches it. */
  :global(.asset-picker) {
    background: var(--tk-surface-raised);
    border: 1px solid var(--tk-border);
    border-radius: 8px;
    box-shadow: var(--tk-shadow-pop);
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: min(24rem, calc(100dvh - 16px));
    padding: 8px;
    width: min(22rem, calc(100vw - 16px));
    z-index: 420;
  }
  :global(.asset-picker.asset-picker-sheet) {
    max-height: 75dvh;
    width: auto;
  }
  .head {
    display: flex;
    flex: none;
    gap: 6px;
  }
  .filter {
    background: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    flex: 1;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    min-width: 0;
    padding: 4px 8px;
  }
  .list {
    list-style: none;
    margin: 0;
    overflow-y: auto;
    padding: 0;
  }
  .option {
    align-items: center;
    border-radius: 5px;
    cursor: pointer;
    display: flex;
    gap: 10px;
    padding: 4px 6px;
  }
  .option.active {
    background: color-mix(in srgb, var(--tk-accent) 12%, transparent);
  }
  .option > :global(.tile) {
    flex: none;
  }
  .text {
    display: flex;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    line-height: 1.35;
    min-width: 0;
  }
  .name,
  .caption {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .caption,
  .none {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
  }
  .none {
    margin: 4px 6px;
  }
  @media (max-width: 767.98px), (pointer: coarse) {
    .filter {
      font-size: 16px;
      min-height: 40px;
    }
    .head .tk-btn,
    :global(.asset-picker-trigger) {
      min-height: 40px;
    }
  }
</style>
