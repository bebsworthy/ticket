<script lang="ts">
  import { ICON_PATHS, type AssetIconName } from "./icons.ts";

  let { name, size = 14 }: { name: AssetIconName; size?: number } = $props();
</script>

<svg class="icon" viewBox="0 0 16 16" width={size} height={size} aria-hidden="true" focusable="false"><path d={ICON_PATHS[name]} /></svg>

<style>
  .icon {
    fill: none;
    flex: none;
    stroke: currentcolor;
    stroke-linecap: round;
    stroke-linejoin: round;
    stroke-width: 1.6;
  }
</style>
