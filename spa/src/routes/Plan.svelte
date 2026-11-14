<script lang="ts">
  // Plan route (/:code/plan, TCK-0138) — the parallel work plan, READ-ONLY:
  // streams laid out in waves (topological layers of the `after` graph),
  // each stream an ordered column of ticket cards with its state and
  // progress; the unplanned todo tickets in a side list. Plans are written
  // on the CLI (`ticket plan set`) — the plan is advisory sequencing for
  // agents, so the view only shows it.
  //
  // One fetch (`GET /api/plan`, every state computed server-side); SSE
  // `plan` events and every `task`/`link` event invalidate it
  // (events/feed.svelte.ts), since stream states derive from ticket status.
  import { untrack } from "svelte";
  import { planGet } from "../api/plan.ts";
  import { useQuery, projectKey } from "../state/queries.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { progressLabel, progressRatio, stateCounts, stateLabel, waveColumns } from "../lib/plan.ts";
  import { statusColor } from "../lib/statusColor.ts";
  import type { PlanData } from "../api/types.ts";

  let { code }: { code: string } = $props();
  const projectCode = untrack(() => code);

  const plan = useQuery<PlanData>(projectKey(projectCode, "/api/plan"), () => planGet());
  $effect(() => {
    plan.mounted = true;
    return () => {
      plan.mounted = false;
    };
  });

  const waves = $derived(plan.data ? waveColumns(plan.data) : []);
  const counts = $derived(plan.data ? stateCounts(plan.data) : null);

  function open(event: MouseEvent, id: string): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(`/${projectCode}/t/${encodeURIComponent(id)}`);
  }
</script>

<section class="plan" data-testid="plan">
  <header class="head">
    <h1 class="tk-page-title">{projectCode} plan</h1>
    {#if plan.data && counts && plan.data.streams.length > 0}
      <p class="summary" data-testid="plan-summary">
        {plan.data.streams.length} streams · {counts.done} done · {counts.active} active ·
        {counts.ready} ready · {counts.waiting} waiting
      </p>
    {/if}
  </header>

  {#if plan.error}
    <p class="error" data-testid="plan-error">{(plan.error as Error).message}</p>
  {:else if !plan.data}
    <p class="muted">Loading…</p>
  {:else}
    <div class="layout">
      <div class="waves" data-testid="plan-waves">
        {#if waves.length === 0}
          <p class="muted empty" data-testid="plan-empty">
            No plan yet. Agents write one with <code>ticket plan set</code>; it groups
            todo tickets into streams that run in parallel.
          </p>
        {/if}
        {#each waves as wave, index (index)}
          <section class="wave" data-testid="plan-wave" aria-label={`Wave ${index + 1}`}>
            <h2 class="tk-section-label">Wave {index + 1}</h2>
            <div class="streams">
              {#each wave as stream (stream.name)}
                <article
                  class="stream"
                  data-testid="plan-stream"
                  data-stream={stream.name}
                  data-state={stream.state}
                >
                  <header class="stream-head">
                    <h3 class="name mono">{stream.name}</h3>
                    <span class="state" data-state={stream.state} data-testid="plan-stream-state">
                      {stateLabel(stream)}
                    </span>
                  </header>
                  <p class="meta">
                    <span data-testid="plan-stream-progress">{progressLabel(stream)}</span>
                    {#if stream.after.length > 0}
                      <span>· after {stream.after.join(", ")}</span>
                    {/if}
                    {#if stream.claimed_by}
                      <span data-testid="plan-stream-claim">· claimed by {stream.claimed_by}</span>
                    {/if}
                  </p>
                  <div
                    class="bar"
                    role="progressbar"
                    aria-label={`${stream.name} progress`}
                    aria-valuemin="0"
                    aria-valuemax={stream.progress.total}
                    aria-valuenow={stream.progress.done}
                  >
                    <span style="width: {Math.round(progressRatio(stream) * 100)}%"></span>
                  </div>
                  <ol class="cards">
                    {#each stream.tickets as ticket (ticket.id)}
                      <li>
                        <a
                          class="card"
                          class:closed={ticket.closed}
                          class:deleted={ticket.deleted}
                          class:current={ticket.id === stream.current}
                          href={`/${projectCode}/t/${encodeURIComponent(ticket.id)}`}
                          data-testid="plan-card"
                          data-id={ticket.id}
                          aria-current={ticket.id === stream.current ? "step" : undefined}
                          onclick={(event) => open(event, ticket.id)}
                        >
                          <span class="line">
                            <span class="dot" style="background: {statusColor(ticket.status)}" aria-hidden="true"></span>
                            <span class="id mono">{ticket.id}</span>
                            <span class="status">{ticket.deleted ? "deleted" : ticket.status}</span>
                          </span>
                          <span class="title">{ticket.title}</span>
                          {#if ticket.assignee || (ticket.blocked_by.length > 0 && !ticket.closed)}
                            <span class="flags">
                              {#if ticket.assignee}<span>{ticket.assignee}</span>{/if}
                              {#if ticket.blocked_by.length > 0 && !ticket.closed}
                                <span class="blocked">blocked by {ticket.blocked_by.join(", ")}</span>
                              {/if}
                            </span>
                          {/if}
                        </a>
                      </li>
                    {/each}
                  </ol>
                </article>
              {/each}
            </div>
          </section>
        {/each}
      </div>
      <aside class="side" data-testid="plan-unplanned" aria-label="Unplanned todo">
        <h2 class="tk-section-label">Unplanned todo</h2>
        {#if plan.data.unplanned.length === 0}
          <p class="muted">Every todo ticket is in a stream.</p>
        {:else}
          <ul>
            {#each plan.data.unplanned as ticket (ticket.id)}
              <li>
                <a
                  href={`/${projectCode}/t/${encodeURIComponent(ticket.id)}`}
                  data-testid="plan-unplanned-item"
                  onclick={(event) => open(event, ticket.id)}
                >
                  <span class="id mono">{ticket.id}</span>
                  <span class="title">{ticket.title}</span>
                </a>
              </li>
            {/each}
          </ul>
        {/if}
      </aside>
    </div>
  {/if}
</section>

<style>
  /* TCK-0101: type from .tk-page-title / .tk-section-label (tokens.css). */
  .plan {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
  }
  .head h1 {
    margin: 0;
  }
  .summary,
  .muted {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-1) 0 0;
  }
  .error {
    color: var(--tk-danger);
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .layout {
    align-items: flex-start;
    display: flex;
    gap: var(--tk-space-4);
  }
  .waves {
    display: flex;
    flex: 1;
    gap: var(--tk-space-4);
    min-width: 0;
    overflow-x: auto;
    padding-bottom: var(--tk-space-2);
  }
  .empty code {
    font-family: var(--tk-font-mono);
  }
  .wave {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
  }
  .wave h2 {
    margin: 0;
  }
  .streams {
    display: flex;
    gap: var(--tk-space-3);
  }
  .stream {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    padding: var(--tk-space-3);
    width: 16rem;
  }
  .stream[data-state="done"] {
    opacity: 0.75;
  }
  .stream-head {
    align-items: baseline;
    display: flex;
    gap: var(--tk-space-2);
    justify-content: space-between;
  }
  .name {
    font-size: var(--tk-font-size-lg);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .state {
    border: 1px solid var(--tk-border);
    border-radius: 999px;
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    padding: 2px 8px;
    white-space: nowrap;
  }
  .state[data-state="ready"] {
    border-color: var(--tk-accent);
    color: var(--tk-text);
  }
  .state[data-state="active"] {
    border-color: var(--tk-status-doing);
    color: var(--tk-status-doing-ink);
  }
  .state[data-state="done"] {
    border-color: var(--tk-status-done);
  }
  .meta {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 0;
  }
  .bar {
    background: var(--tk-bg);
    border-radius: 999px;
    height: 4px;
    overflow: hidden;
  }
  .bar span {
    background: var(--tk-status-done);
    display: block;
    height: 100%;
  }
  .cards,
  .side ul {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .card {
    background: var(--tk-surface-raised);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
    padding: var(--tk-space-2);
    text-decoration: none;
  }
  .card:hover {
    border-color: var(--tk-accent);
  }
  .card.current {
    border-color: var(--tk-accent);
    box-shadow: inset 3px 0 0 var(--tk-accent);
  }
  .card.closed .title {
    color: var(--tk-text-muted);
  }
  .card.deleted .title,
  .card.deleted .id {
    text-decoration: line-through;
  }
  .line {
    align-items: center;
    display: flex;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-1);
  }
  .dot {
    border-radius: 50%;
    display: inline-block;
    height: 8px;
    width: 8px;
  }
  .status,
  .flags {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
  }
  .flags {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1);
  }
  .blocked {
    color: var(--tk-danger);
  }
  .title {
    font-size: var(--tk-font-size-sm);
    overflow-wrap: anywhere;
  }
  .side {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    flex: 0 0 16rem;
    gap: var(--tk-space-2);
    padding: var(--tk-space-3);
  }
  .side h2 {
    margin: 0;
  }
  .side a {
    color: var(--tk-text);
    display: flex;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    text-decoration: none;
  }
  .side a:hover .title {
    text-decoration: underline;
  }
  .side .id {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
  }
  @media (max-width: 48rem) {
    .layout {
      flex-direction: column;
    }
    .side {
      flex: none;
      width: 100%;
    }
  }
</style>
