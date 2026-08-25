<script lang="ts">
  // Open-questions inbox route (/:code/q) — the SHELL (TCK-0025 fills the
  // inbox: per-ticket question feeds, answer/approve flows). This ticket
  // ships the route + the future inbox's data source: the open-scope task
  // list, with each ticket's open-question count linked to its detail.
  import { taskShow, tasksList } from "../api/tasks.ts";
  import { useQuery } from "../state/queries.svelte.ts";
  import type { TaskListData } from "../api/types.ts";

  let { code }: { code: string } = $props();

  const board = useQuery<TaskListData>("/api/tasks", () => tasksList({ limit: 0 }));

  $effect(() => {
    board.mounted = true;
    return () => {
      board.mounted = false;
    };
  });

  // Per-ticket open counts arrive with the detail payload; the shell
  // lazily fetches counts for the first page of tickets (bounded — the
  // real inbox lands with TCK-0025's server-side surface).
  const counts = useQuery<Record<string, number>>(
    "/api/tasks:open-questions",
    async () => {
      const rows = board.data?.rows ?? [];
      const out: Record<string, number> = {};
      for (const row of rows.slice(0, 10)) {
        const show = await taskShow(row.id);
        out[row.id] = show.open_questions;
      }
      return out;
    },
  );

  $effect(() => {
    counts.mounted = true;
    return () => {
      counts.mounted = false;
    };
  });
</script>

<section class="inbox" data-testid="questions-inbox">
  <h1>{code} open questions</h1>
  <p class="note">inbox shell — per-ticket feeds and answer flows land with TCK-0025</p>
  {#if board.error}
    <p class="error" data-testid="inbox-error">{(board.error as Error).message}</p>
  {:else if board.loading && !board.data}
    <p data-testid="inbox-loading">loading…</p>
  {:else}
    <ul data-testid="inbox-list">
      {#each board.data?.rows ?? [] as ticket (ticket.id)}
        <li>
          <a href={`/${code}/t/${encodeURIComponent(ticket.id)}`}>{ticket.id}</a>
          <span class="title">{ticket.title}</span>
          {#if (counts.data?.[ticket.id] ?? 0) > 0}
            <span class="count">{counts.data?.[ticket.id]} open</span>
          {/if}
        </li>
      {:else}
        <li class="empty">no open tickets — questions ride open tickets</li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  h1 {
    font-size: var(--tk-font-size-lg);
    margin: 0 0 var(--tk-space-2);
  }
  .note {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 var(--tk-space-4);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    align-items: baseline;
    display: flex;
    gap: var(--tk-space-3);
  }
  a {
    color: var(--tk-accent);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    text-decoration: none;
  }
  .title {
    color: var(--tk-text);
  }
  .count {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
  }
  .empty {
    color: var(--tk-text-muted);
  }
  .error {
    color: var(--tk-danger);
  }
</style>
