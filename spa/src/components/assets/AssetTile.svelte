<script lang="ts">
  // AssetTile (TCK-sf0w) — an asset's 40px tile: the picture for images and
  // SVG (`src`; an <img>, never inline markup), else the kind's tinted tile
  // with its icon and short name. A picture that fails to load shows the
  // kind tile.
  import type { AssetKind, AssetRow } from "../../api/types.ts";
  import { kindColor, kindShort } from "../../lib/assetKind.ts";
  import AssetIcon from "./AssetIcon.svelte";
  import type { AssetIconName } from "./icons.ts";

  let {
    asset,
    src = null,
    faded = false,
  }: {
    asset: Pick<AssetRow, "kind" | "filename">;
    /** The picture's URL (null: the kind tile). */
    src?: string | null;
    /** A file still on its way. */
    faded?: boolean;
  } = $props();

  const ICONS: Record<AssetKind, AssetIconName> = {
    image: "file",
    svg: "flow",
    html: "code",
    markdown: "md",
    mermaid: "flow",
    json: "braces",
    pdf: "doc",
    text: "doc",
    other: "file",
  };

  let failed = $state<string | null>(null);
</script>

{#if src !== null && failed !== src}
  <span class="tile" class:faded>
    <img {src} alt="" loading="lazy" decoding="async" referrerpolicy="no-referrer" onerror={() => (failed = src)} />
  </span>
{:else}
  <span class="tile kind" data-kind={asset.kind} style:--kc={kindColor(asset.kind)}>
    <AssetIcon name={ICONS[asset.kind]} size={16} />
    <span class="short">{kindShort(asset)}</span>
  </span>
{/if}

<style>
  .tile {
    align-items: center;
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: 5px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 2px;
    height: 40px;
    justify-content: center;
    overflow: hidden;
    width: 40px;
  }
  img {
    display: block;
    height: 100%;
    object-fit: cover;
    width: 100%;
  }
  .faded {
    opacity: 0.55;
  }
  .kind {
    background: color-mix(in srgb, var(--kc) 12%, var(--tk-surface));
    border-color: color-mix(in srgb, var(--kc) 35%, var(--tk-border));
    color: var(--kc);
  }
  .short {
    font: 600 9px/1 var(--tk-font-mono);
    letter-spacing: 0.02em;
  }
  @media (max-width: 767.98px), (pointer: coarse) {
    .tile {
      height: 48px;
      width: 48px;
    }
  }
</style>
