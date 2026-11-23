<script lang="ts">
  // AssetViewerHost (TCK-xfx1) — the asset viewer of a surface that is not
  // the ticket's page (the question page, the inboxes): the lazy dialog over
  // one ticket's assets, open at `aid` in local state. Closing hands focus
  // back to what had it.
  import { assetUrlMap } from "../lib/assetUrls.ts";
  import { theme } from "../lib/theme.svelte.ts";
  import type { AssetRow } from "../api/types.ts";

  let {
    ticketId,
    code,
    assets,
    aid,
    onMove,
    onClose,
  }: {
    ticketId: string;
    /** The ticket's own project. */
    code: string;
    assets: readonly AssetRow[];
    /** The shown asset. */
    aid: string;
    onMove: (aid: string) => void;
    onClose: () => void;
  } = $props();

  const live = $derived(assets.filter((row) => row.deleted_at === null));
  const index = $derived(live.findIndex((row) => row.id === aid));
  const urls = $derived(assetUrlMap(ticketId, code, live));

  let Dialog = $state<typeof import("./AssetViewerDialog.svelte").default | null>(null);
  let failed = $state(false);
  const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;

  $effect(() => {
    let wanted = true;
    import("./AssetViewerDialog.svelte").then(
      (module) => {
        if (wanted) Dialog = module.default;
      },
      () => {
        failed = true; // a stale page naming deleted chunks
      },
    );
    return () => {
      wanted = false;
    };
  });

  function close(): void {
    onClose();
    opener?.focus({ preventScroll: true });
  }
</script>

{#if Dialog && index >= 0}
  <Dialog
    {ticketId}
    assets={live}
    bind:index={() => index, (next: number) => {
      const row = live[next];
      if (row) onMove(row.id);
    }}
    assetUrls={urls}
    scheme={theme.applied}
    onClose={close}
  />
{:else if failed}
  <p class="failed" role="alert">The asset viewer failed to load. Reload the page.</p>
{/if}

<style>
  .failed {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
  }
</style>
