<script lang="ts">
  // TicketCard — one board card (the interactive board is TCK-0024; this
  // is the shell's card: title, status, theme, link to the detail route).
  import StatusBadge from "./StatusBadge.svelte";
  import ThemeChip from "./ThemeChip.svelte";
  import { router } from "../lib/router.svelte.ts";
  import type { Ticket } from "../api/types.ts";

  let { ticket }: { ticket: Ticket } = $props();

  function open(): void {
    router.go(`/${ticket.id.split("-")[0]}/t/${encodeURIComponent(ticket.id)}`);
  }
</script>

<button class="card" type="button" data-testid="ticket-card" onclick={open}>
  <span class="title">{ticket.title}</span>
  <span class="meta">
    <StatusBadge status={ticket.status} />
    {#if ticket.theme}
      <ThemeChip slug={ticket.theme} />
    {/if}
    <span class="id">{ticket.id}</span>
  </span>
</button>

<style>
  .card {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: pointer;
    display: flex;
    flex-direction: column;
    font: inherit;
    gap: var(--tk-space-2);
    padding: var(--tk-space-3);
    text-align: left;
    width: 100%;
  }
  .card:hover {
    border-color: var(--tk-accent);
  }
  .title {
    color: var(--tk-text);
    font-size: var(--tk-font-size);
  }
  .meta {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
  }
  .id {
    font-family: var(--tk-font-mono);
  }
</style>
