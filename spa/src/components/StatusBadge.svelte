<script lang="ts">
  // StatusBadge — a status pill on the fixed semantic token (known six) or
  // the deterministic hash fallback (lib/statusColor.ts).
  import { statusColor } from "../lib/statusColor.ts";

  let { status }: { status: string } = $props();
  let color = $derived(statusColor(status));
</script>

<span class="badge" data-status={status} data-testid="status-badge" style="color: {color}; border-color: {color}">
  {status}
</span>

<style>
  .badge {
    display: inline-block;
    border: 1px solid;
    border-radius: 999px;
    font-size: var(--tk-font-size-sm);
    line-height: 1;
    padding: 3px 8px;
    text-transform: lowercase;
    white-space: nowrap;
  }
</style>
