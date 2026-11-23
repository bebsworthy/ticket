<script lang="ts">
  // AssetVersions (TCK-sf0w) — an asset's versions, newest first, as the
  // server records them (TCK-33rh): metadata only, the older bytes are in
  // git. A popover at `anchor` (the row, or the viewer's button), a bottom
  // sheet on a phone. Portalled for the reason AssetMenu is.
  import { Popover } from "bits-ui";
  import { assetVersions, type AssetVersion } from "../../api/assets.ts";
  import type { AssetRow } from "../../api/types.ts";
  import { actorText } from "../../lib/actor.ts";
  import { humanSize } from "../../lib/assetKind.ts";
  import { compact } from "../../lib/compact.svelte.ts";
  import { ownKeys } from "../../lib/ownKeys.ts";
  import { absoluteStamp } from "../../lib/questions.ts";
  import AssetIcon from "./AssetIcon.svelte";

  let {
    ticketId,
    code,
    asset,
    anchor,
    onClose,
    onReturnFocus,
  }: {
    ticketId: string;
    code: string | null;
    asset: AssetRow;
    anchor: HTMLElement | null;
    onClose: () => void;
    onReturnFocus: () => void;
  } = $props();

  let versions = $state.raw<AssetVersion[] | null>(null);
  let error = $state<string | null>(null);

  // Again when a replace lands under the open list.
  $effect(() => {
    void asset.sha256;
    let live = true;
    assetVersions(ticketId, asset.id, code).then(
      (data) => {
        if (live) {
          versions = data.versions;
          error = null;
        }
      },
      (cause: unknown) => {
        if (live) error = cause instanceof Error ? cause.message : String(cause);
      },
    );
    return () => (live = false);
  });

  const STAMP = new Intl.DateTimeFormat("en-US", {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  });
  const STAMP_YEAR = new Intl.DateTimeFormat("en-US", { year: "numeric", month: "short", day: "numeric" });

  /** `Nov 16, 11:42`; another year's is `Nov 16, 2025`. */
  function when(iso: string): string {
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return iso;
    return (date.getFullYear() === new Date().getFullYear() ? STAMP : STAMP_YEAR).format(date);
  }

  /** A pathspec: the page knows neither the project's mirror directory nor
   * the ticket folder's title slug. */
  const gitLog = $derived(`git log -- '*/${ticketId}-*/assets/${asset.filename.replace(/'/g, `'\\''`)}'`);

  let closing = false;
  function close(): void {
    closing = true;
    onClose();
  }

  // Bits re-mounts its focus scope while the popover opens, which calls
  // this too: only a closed one hands the focus back.
  function onCloseAutoFocus(event: Event): void {
    event.preventDefault();
    if (closing) onReturnFocus();
  }
</script>

{#snippet content()}
  <div class="pop-head">
    <AssetIcon name="history" />
    <b>Versions · <span class="mono">{asset.filename}</span></b>
    <button type="button" class="tk-iconbtn" aria-label="Close" data-testid="asset-versions-close" onclick={close}>
      <AssetIcon name="x" />
    </button>
  </div>
  {#if error !== null}
    <p class="note error" role="alert">{error}</p>
  {:else if versions === null}
    <p class="note">Loading…</p>
  {:else}
    <ol class="vlist" reversed>
      {#each versions as version, at (version.n)}
        <li class:cur={at === 0} data-testid={`asset-version-row-${version.n}`}>
          <span class="vn">v{version.n}</span>
          <span class="when" title={absoluteStamp(version.at)}
            >{when(version.at)}{#if at === 0}<span class="curtag">current</span>{/if}</span
          >
          <span class="sz">{humanSize(version.size)}</span>
          <span class="sub"
            ><span class="mono">{version.sha8}</span>{#if version.by}{" · "}{actorText(version.by, true)}{/if}{#if version.name !== asset.filename}{" · was "}<span
                class="mono">{version.name}</span
              >{/if}</span
          >
        </li>
      {/each}
    </ol>
  {/if}
  <p class="pop-foot">Older bytes are in git: <code>{gitLog}</code></p>
{/snippet}

<Popover.Root
  open
  onOpenChange={(next) => {
    if (!next) close();
  }}
>
  <Popover.Portal>
    {#if compact.current}
      <div class="tk-sheet-scrim"></div>
      <Popover.ContentStatic
        class="tk-sheet asset-versions"
        data-own-keys
        data-testid="asset-versions"
        data-sheet
        aria-label={`Versions of ${asset.filename}`}
        onkeydown={ownKeys}
        {onCloseAutoFocus}
      >
        {@render content()}
      </Popover.ContentStatic>
    {:else}
      <Popover.Content
        class="asset-versions asset-versions-pop"
        customAnchor={anchor}
        align="end"
        side="bottom"
        sideOffset={4}
        collisionPadding={8}
        strategy="fixed"
        data-own-keys
        data-testid="asset-versions"
        aria-label={`Versions of ${asset.filename}`}
        onkeydown={ownKeys}
        {onCloseAutoFocus}
      >
        {@render content()}
      </Popover.Content>
    {/if}
  </Popover.Portal>
</Popover.Root>

<style>
  /* Bits renders these elements, in a portal: no scope hash reaches them. */
  :global(.asset-versions) {
    font-size: var(--tk-font-size-sm);
    outline: none;
  }
  :global(.asset-versions-pop) {
    background: var(--tk-surface-raised);
    border: 1px solid var(--tk-border);
    border-radius: 8px;
    box-shadow: var(--tk-shadow-pop);
    padding: 8px 0 6px;
    width: min(300px, calc(100vw - 16px));
    z-index: 420;
  }
  .pop-head {
    align-items: center;
    border-bottom: 1px solid var(--tk-border);
    display: flex;
    gap: 8px;
    padding: 0 10px 6px;
  }
  .pop-head b {
    flex: 1;
    font-weight: 600;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mono,
  code {
    font-family: var(--tk-font-mono);
  }
  .note {
    color: var(--tk-text-muted);
    margin: 0;
    padding: 8px 10px;
  }
  .note.error {
    color: var(--tk-danger);
  }
  .vlist {
    list-style: none;
    margin: 0;
    max-height: 40vh;
    overflow-y: auto;
    padding: 4px 0;
  }
  .vlist li {
    align-items: baseline;
    display: grid;
    gap: 2px 8px;
    grid-template-columns: 30px minmax(0, 1fr) auto;
    padding: 5px 10px;
  }
  .vlist li.cur {
    background: color-mix(in srgb, var(--tk-accent) 9%, transparent);
  }
  .vn {
    font: 600 11px/1.5 var(--tk-font-mono);
  }
  .sub {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    grid-column: 2 / 4;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sz {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
  }
  .curtag {
    background: var(--tk-accent);
    border-radius: 3px;
    color: var(--tk-on-accent);
    font-size: 9px;
    font-weight: 600;
    letter-spacing: 0.05em;
    line-height: 1.6;
    margin-left: 4px;
    padding: 0 4px;
    text-transform: uppercase;
  }
  .pop-foot {
    border-top: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 0;
    padding: 6px 10px 0;
  }
  .pop-foot code {
    background: color-mix(in srgb, var(--tk-text) 7%, transparent);
    border-radius: 3px;
    overflow-wrap: anywhere;
    padding: 0 3px;
  }
</style>
