<script lang="ts">
  // AssetMenu (TCK-sf0w) — a row's ⋯ menu: a Bits UI DropdownMenu
  // (role="menu", arrow keys, Esc) under the button, or a bottom sheet on a
  // phone. The content is portalled: the sidebar is a sticky scroller, and
  // a fixed sheet inside one would stack and clip with it. Closing hands
  // focus back to the row (`onReturnFocus`) before the chosen action runs,
  // so an action that moves focus itself keeps it.
  import { DropdownMenu } from "bits-ui";
  import { tick } from "svelte";
  import type { AssetRow } from "../../api/types.ts";
  import { compact } from "../../lib/compact.svelte.ts";
  import { ownKeys } from "../../lib/ownKeys.ts";
  import AssetIcon from "./AssetIcon.svelte";
  import { menuItems, type AssetAction } from "./actions.ts";

  let {
    asset,
    readonly = false,
    downloadHref,
    open = $bindable(false),
    onAction,
    onReturnFocus,
  }: {
    asset: AssetRow;
    readonly?: boolean;
    downloadHref: string;
    open?: boolean;
    onAction: (action: AssetAction) => void;
    onReturnFocus: () => void;
  } = $props();

  let menuEl: HTMLElement | null = $state(null);
  // `select` hands focus back itself, before its action runs.
  let picked = false;
  let closing = false;
  // Bits opens on a touch's pointerup; the tap's click then lands on
  // whatever the sheet put under the finger. The click opens it instead.
  let touched = false;
  const items = $derived(menuItems(asset, readonly));

  // As CardMenu: the first item is focused here (preventScroll), not by the
  // scope's open-autofocus.
  $effect(() => {
    if (!open) return;
    picked = closing = false;
    const menu = menuEl;
    queueMicrotask(() => menu?.querySelector<HTMLElement>('[role="menuitem"]')?.focus({ preventScroll: true }));
  });

  // The menu hangs off the row: a scroll of the page under it closes it.
  $effect(() => {
    if (!open || compact.current) return;
    const onScroll = (event: Event): void => {
      if (menuEl && event.target instanceof Node && menuEl.contains(event.target)) return;
      close();
    };
    window.addEventListener("scroll", onScroll, true);
    return () => window.removeEventListener("scroll", onScroll, true);
  });

  function close(): void {
    closing = true;
    open = false;
  }

  // Bits re-mounts its focus scope while the menu opens, which calls this
  // too: only a closing menu hands the focus back. (A flag: a teardown
  // reads `open` as it was.)
  function onCloseAutoFocus(event: Event): void {
    event.preventDefault();
    if (closing && !picked) onReturnFocus();
  }

  async function select(action: AssetAction): Promise<void> {
    picked = true;
    open = false;
    await tick();
    onReturnFocus();
    onAction(action);
  }
</script>

{#snippet list(sheet: boolean)}
  {#each items as item (item.action)}
    {#if item.action === "remove" && !sheet}
      <DropdownMenu.Separator class="asset-menu-sep" />
    {/if}
    {#if item.action === "download"}
      <DropdownMenu.Item class="asset-menu-item" onSelect={close}>
        {#snippet child({ props })}
          <a
            {...props}
            href={downloadHref}
            download={asset.filename}
            referrerpolicy="no-referrer"
            data-testid="asset-menu-download"
          >
            <AssetIcon name={item.icon} />{item.label}
          </a>
        {/snippet}
      </DropdownMenu.Item>
    {:else}
      <DropdownMenu.Item
        class="asset-menu-item"
        data-danger={item.action === "remove" ? "" : undefined}
        data-testid={`asset-menu-${item.action}`}
        onSelect={() => void select(item.action)}
      >
        <AssetIcon name={item.icon} />{item.label}{#if item.key && !sheet}<kbd class="tk-kbd asset-menu-key" aria-hidden="true">{item.key}</kbd>{/if}
      </DropdownMenu.Item>
    {/if}
  {/each}
{/snippet}

<DropdownMenu.Root
  bind:open
  onOpenChange={(next) => {
    closing = !next;
  }}
>
  <DropdownMenu.Trigger
    type="button"
    class="tk-iconbtn"
    tabindex={-1}
    aria-label={`More actions for ${asset.filename}`}
    title="More (.)"
    data-testid={`asset-more-${asset.id}`}
    onpointerup={(event) => {
      touched = event.pointerType === "touch";
      if (touched) event.preventDefault();
    }}
    onclick={() => {
      if (touched) open = !open;
      touched = false;
    }}
  >
    <AssetIcon name="more" />
  </DropdownMenu.Trigger>
  {#if open}
    <DropdownMenu.Portal>
      {#if compact.current}
        <div class="tk-sheet-scrim"></div>
        <DropdownMenu.ContentStatic
          class="tk-sheet asset-sheet"
          bind:ref={menuEl}
          loop
          data-own-keys
          data-testid="asset-menu"
          data-sheet
          aria-label={`${asset.filename} actions`}
          onkeydown={ownKeys}
          onOpenAutoFocus={(event: Event) => event.preventDefault()}
          {onCloseAutoFocus}
        >
          <p class="asset-sheet-title">
            <span class="mono">{asset.filename}</span>{#if asset.version > 1}{" · "}v{asset.version}{/if}
          </p>
          {@render list(true)}
        </DropdownMenu.ContentStatic>
      {:else}
        <DropdownMenu.Content
          class="asset-menu"
          bind:ref={menuEl}
          loop
          align="end"
          side="bottom"
          sideOffset={4}
          collisionPadding={8}
          strategy="fixed"
          preventScroll={false}
          data-own-keys
          data-testid="asset-menu"
          aria-label={`${asset.filename} actions`}
          onkeydown={ownKeys}
          onOpenAutoFocus={(event: Event) => event.preventDefault()}
          {onCloseAutoFocus}
        >
          {@render list(false)}
        </DropdownMenu.Content>
      {/if}
    </DropdownMenu.Portal>
  {/if}
</DropdownMenu.Root>

<style>
  /* Bits renders these elements, in a portal: no scope hash reaches them. */
  :global(.asset-menu) {
    background: var(--tk-surface-raised);
    border: 1px solid var(--tk-border);
    border-radius: 8px;
    box-shadow: var(--tk-shadow-pop);
    min-width: 196px;
    padding: 4px;
    z-index: 420;
  }
  :global(.asset-menu-item) {
    align-items: center;
    border-radius: 5px;
    color: var(--tk-text);
    cursor: pointer;
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    min-height: 26px;
    outline: none;
    padding: 3px 8px;
    text-decoration: none;
  }
  :global(.asset-menu-item:hover),
  :global(.asset-menu-item[data-highlighted]),
  :global(.asset-menu-item:focus) {
    background: color-mix(in srgb, var(--tk-accent) 12%, transparent);
  }
  :global(.asset-menu-item[data-danger]) {
    color: var(--tk-danger);
  }
  :global(.asset-menu-key) {
    margin-left: auto;
  }
  :global(.asset-menu-sep) {
    background: var(--tk-border);
    height: 1px;
    margin: 4px 2px;
  }
  :global(.asset-sheet .asset-menu-item) {
    border-radius: 8px;
    font-size: var(--tk-font-size);
    gap: 12px;
    min-height: 46px;
    padding: 0 12px;
  }
  .asset-sheet-title {
    border-bottom: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 4px;
    overflow-wrap: anywhere;
    padding: 2px 10px 8px;
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
</style>
