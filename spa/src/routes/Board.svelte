<script lang="ts">
  // Board route (/:code) — the shell TCK-0024 fills with the interactive
  // kanban; this ticket ships the route + data loading: tasks grouped into
  // the six canonical status columns (unknown statuses fold into a
  // deterministic "other" bucket per the free-form-statuses rule).
  import { tasksList } from "../api/tasks.ts";
  import { useQuery } from "../state/queries.svelte.ts";
  import type { TaskListData, Ticket } from "../api/types.ts";
  import { STATUS_ORDER, isKnownStatus } from "../lib/statusColor.ts";
  import TicketCard from "../components/TicketCard.svelte";

  let { code }: { code: string } = $props();

  const board = useQuery<TaskListData>("/api/tasks", () => tasksList({ limit: 0 }));

  $effect(() => {
    board.mounted = true;
    return () => {
      board.mounted = false;
    };
  });

  interface Column {
    status: string;
    tickets: Ticket[];
  }

  let columns = $derived.by(() => {
    const rows = board.data?.rows ?? [];
    const byStatus = new Map<string, Ticket[]>();
    const order: string[] = [];
    for (const row of rows) {
      const bucket = isKnownStatus(row.status) ? row.status : "other";
      if (!byStatus.has(bucket)) {
        byStatus.set(bucket, []);
        order.push(bucket);
      }
      (byStatus.get(bucket) as Ticket[]).push(row);
    }
    const known = STATUS_ORDER.filter((status) => byStatus.has(status)).map((status) => ({
      status,
      tickets: byStatus.get(status) as Ticket[],
    })) as Column[];
    // The GET default scope is the open statuses; closed columns appear
    // when present, unknown buckets always land last.
    const closed = known.filter((column) => column.status === "done" || column.status === "canceled");
    const open = known.filter((column) => column.status !== "done" && column.status !== "canceled");
    const others = order
      .filter((status) => status === "other")
      .map((status) => ({ status, tickets: byStatus.get(status) as Ticket[] }));
    return [...open, ...closed, ...others];
  });
</script>

<section class="board" data-testid="board">
  <h1>{code} board</h1>
  {#if board.error}
    <p class="error" data-testid="board-error">{(board.error as Error).message}</p>
  {/if}
  {#if board.loading && !board.data}
    <p data-testid="board-loading">loading…</p>
  {:else}
    <div class="columns">
      {#each columns as column (column.status)}
        <section class="column" data-testid="board-column" data-status={column.status}>
          <h2>{column.status} <span class="count">{column.tickets.length}</span></h2>
          {#each column.tickets as ticket (ticket.id)}
            <TicketCard {ticket} />
          {/each}
        </section>
      {:else}
        <p data-testid="board-empty">no tickets — the registry default scope is the open statuses</p>
      {/each}
    </div>
  {/if}
</section>

<style>
  h1 {
    font-size: var(--tk-font-size-lg);
    margin: 0 0 var(--tk-space-4);
  }
  h2 {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    text-transform: lowercase;
  }
  .columns {
    align-items: start;
    display: grid;
    gap: var(--tk-space-4);
    grid-auto-flow: column;
    grid-auto-columns: minmax(220px, 1fr);
    overflow-x: auto;
    padding-bottom: var(--tk-space-3);
  }
  .column {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    min-width: 0;
  }
  .count {
    color: var(--tk-text-muted);
  }
  .error {
    color: var(--tk-danger);
  }
</style>
