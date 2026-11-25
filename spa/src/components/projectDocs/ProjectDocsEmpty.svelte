<script lang="ts">
  // A Docs page with nothing to show, and why (TCK-k59a).
  import type { Snippet } from "svelte";

  let { title, testid, children }: { title: string; testid: string; children: Snippet } = $props();
</script>

<div class="empty" data-testid={testid} role="status">
  <b>{title}</b>
  {@render children()}
</div>

<style>
  .empty {
    color: var(--tk-text-muted);
    margin: 0 auto;
    max-width: 34rem;
    padding: 48px 16px;
    text-align: center;
  }
  b {
    color: var(--tk-text);
  }
  .empty :global(p) {
    margin: 14px 0;
    overflow-wrap: anywhere;
  }
  .empty :global(a) {
    text-decoration: none;
  }
</style>
