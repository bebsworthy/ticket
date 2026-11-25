<script lang="ts">
  // Streams route (/:code/streams, TCK-0138; layout TCK-6bqf) — the work
  // streams, READ-ONLY. The page scrolls down only: "Ready now" (every
  // ready or active stream) first, then one "Then" step per dependency
  // layer of the waiting streams, then the finished streams folded into
  // one closed "Done" block, one line each. Streams wrap in a grid.
  // Ready/active streams show full ticket cards with the current one
  // marked "Next"; waiting streams show compact rows. An unfinished
  // stream's finished tickets fold into one line (TCK-svpd). A blocker shows only when the stream
  // order does not imply it, or it matters now (TCK-ecm6). The todo tickets
  // in no stream sit in a side list. Streams are written on the CLI (`ticket stream set`).
  //
  // The shared filters (TCK-rxzg) HIDE tickets; everything said about a
  // stream or the page still counts the whole of it (lib/streams.ts
  // filterStreams). A plain click opens the peek drawer, as on the timeline.
  //
  // One fetch (`GET /api/streams`, every state computed server-side); SSE
  // `stream` events and every `task`/`link` event invalidate it
  // (events/feed.svelte.ts), since stream states derive from ticket status.
  import { untrack } from "svelte";
  import { streamsGet } from "../api/streams.ts";
  import PeekDrawer from "../components/PeekDrawer.svelte";
  import type { ProjectFeed } from "../events/feed.svelte.ts";
  import { createPeek } from "../lib/peek.svelte.ts";
  import { views } from "../lib/ticketViews.svelte.ts";
  import { useQuery, projectKey } from "../state/queries.svelte.ts";
  import { layout as shell } from "../lib/layout.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import {
    afterDeps,
    filterStreams,
    finishedLabel,
    foldTickets,
    hiddenLabel,
    ownerLabel,
    streamsLayout,
    streamsOrder,
    streamsReleases,
    streamsTitle,
    progressLabel,
    progressRatio,
    shownAssignee,
    shownBlockers,
    startable,
    stateCounts,
    stateLabel,
    stateTitle,
    streamOwner,
    ticketCount,
    unblocks,
    type ShownBlockers,
    type ShownStream,
  } from "../lib/streams.ts";
  import { statusColor } from "../lib/statusColor.ts";
  import type { StreamsData, WorkStream, StreamTicket } from "../api/types.ts";

  let { code, feed }: { code: string; feed: ProjectFeed } = $props();
  const projectCode = untrack(() => code);

  const query = useQuery<StreamsData>(projectKey(projectCode, "/api/streams"), () => streamsGet());
  $effect(() => {
    query.mounted = true;
    return () => {
      query.mounted = false;
    };
  });

  const layout = $derived(query.data ? streamsLayout(query.data) : { steps: [], done: [] });
  const order = $derived(query.data ? streamsOrder(query.data) : { at: new Map(), upstream: new Map() });
  const counts = $derived(query.data ? stateCounts(query.data) : null);

  const shown = $derived(
    query.data
      ? filterStreams(query.data, layout, views.filters)
      : { steps: [], done: [], noStream: [], nothing: false },
  );

  // Typed text opens the folds, so that what it found shows.
  const searching = $derived(views.shared.q.trim().length > 0);

  // What the filter row offers (TCK-jg75).
  $effect(() => {
    views.releases = query.data ? streamsReleases(query.data) : [];
    views.parentTitle = query.data && views.shared.parent ? streamsTitle(query.data, views.shared.parent) : null;
  });

  // The peeked ticket rides the URL beside the filters (the timeline's shape).
  const peek = createPeek({ url: (id) => views.url(id) });
  $effect(() => {
    void router.route;
    untrack(() => peek.sync());
  });

  function open(event: MouseEvent, id: string): void {
    if (!isPlainClick(event)) return; // ⌘/ctrl/middle: the href's new tab
    event.preventDefault();
    peek.show(id);
  }

  const count = (n: number, noun: string) => `${n} ${noun}${n === 1 ? "" : "s"}`;
  const href = (id: string) => `/${projectCode}/t/${encodeURIComponent(id)}`;
</script>

<svelte:window onpopstate={peek.onPopState} onkeydown={(event) => void peek.onEscape(event)} />

{#snippet blockers(shown: ShownBlockers)}
  {#if shown.inOrder.length > 0}
    <span class="blocked" data-testid="streams-card-blocked">blocked by {shown.inOrder.join(", ")}</span>
  {/if}
  {#if shown.outOfOrder.length > 0}
    <span class="blocked" data-testid="streams-card-out-of-order">
      blocked by {shown.outOfOrder.map((g) => `${g.ids.join(", ")} (${g.where})`).join(", ")} · not in stream order
    </span>
  {/if}
{/snippet}

{#snippet dot(ticket: StreamTicket)}
  <span class="dot" style="background: {statusColor(ticket.status)}" aria-hidden="true"></span>
{/snippet}

{#snippet fullCard(stream: WorkStream, ticket: StreamTicket)}
  {@const isNext = ticket.id === stream.current}
  {@const shown = shownBlockers(order, stream, ticket)}
  {@const assignee = shownAssignee(stream, ticket)}
  <a
    class="card"
    class:current={isNext}
    class:peeked={ticket.id === peek.id}
    href={href(ticket.id)}
    data-testid="streams-card"
    data-id={ticket.id}
    aria-current={isNext ? "step" : undefined}
    onclick={(event) => open(event, ticket.id)}
  >
    <span class="line">
      {@render dot(ticket)}
      <span class="id mono">{ticket.id}</span>
      <span class="status">{ticket.status}</span>
      {#if isNext}<span class="next" data-testid="streams-card-next">Next</span>{/if}
    </span>
    <span class="title">{ticket.title}</span>
    {#if assignee !== null || shown.inOrder.length > 0 || shown.outOfOrder.length > 0}
      <span class="flags">
        {#if assignee !== null}<span data-testid="streams-card-assignee">assignee: {assignee}</span>{/if}
        {@render blockers(shown)}
      </span>
    {/if}
  </a>
{/snippet}

{#snippet row(stream: WorkStream, ticket: StreamTicket)}
  {@const assignee = shownAssignee(stream, ticket)}
  <a
    class="card compact"
    class:closed={ticket.closed}
    class:deleted={ticket.deleted}
    class:peeked={ticket.id === peek.id}
    href={href(ticket.id)}
    data-testid="streams-card"
    data-id={ticket.id}
    onclick={(event) => open(event, ticket.id)}
  >
    {@render dot(ticket)}
    <span class="id mono">{ticket.id}</span>
    <span class="title" title={ticket.title}>{ticket.title}</span>
    {#if ticket.deleted || ticket.status === "canceled"}
      <span class="who" data-testid="streams-card-closed">{ticket.deleted ? "deleted" : "canceled"}</span>
    {/if}
    {#if assignee !== null}<span class="who" data-testid="streams-card-assignee">assignee: {assignee}</span>{/if}
    {@render blockers(shownBlockers(order, stream, ticket))}
  </a>
{/snippet}

{#snippet rows(stream: WorkStream, tickets: StreamTicket[])}
  <ol class="rows">
    {#each tickets as ticket (ticket.id)}
      <li>{@render row(stream, ticket)}</li>
    {/each}
  </ol>
{/snippet}

{#snippet after(data: StreamsData, stream: WorkStream, lead: string)}
  {@const deps = afterDeps(data, stream)}
  {#if deps.length > 0}
    <span class="deps" data-testid="stream-after">
      {lead}
      {#each deps as dep (dep.name)}
        <span class="dep mono" class:met={dep.met} data-met={dep.met}>
          {#if dep.met}<span class="check" aria-label="done">✓</span>{/if}{dep.name}
        </span>
      {/each}
    </span>
  {/if}
{/snippet}

<!-- A finished stream: one line, its tickets on a click (TCK-svpd). -->
{#snippet doneStream(data: StreamsData, item: ShownStream)}
  {@const stream = item.stream}
  {@const hidden = hiddenLabel(item)}
  {@const owner = streamOwner(stream)}
  <details
    class="done-stream"
    data-testid="stream"
    data-stream={stream.name}
    data-state={stream.state}
    open={searching}
  >
    <summary>
      <span class="done-name mono">{stream.name}</span>
      <span class="hint" data-testid="stream-progress">{stream.progress.done}/{stream.progress.total}</span>
      {#if owner !== null && owner.name !== stream.name}
        <span class="hint" data-testid="stream-owner">{ownerLabel(stream)}</span>
      {/if}
      <span class="hint">{@render after(data, stream, "after")}</span>
      {#if hidden !== null}<span class="hint" data-testid="stream-hidden">{hidden}</span>{/if}
    </summary>
    {@render rows(stream, item.tickets)}
  </details>
{/snippet}

{#snippet streamCard(data: StreamsData, item: ShownStream)}
  {@const stream = item.stream}
  {@const hidden = hiddenLabel(item)}
  {@const full = startable(stream)}
  {@const fold = foldTickets(item.tickets)}
  {@const owner = streamOwner(stream)}
  {@const next = full ? unblocks(data, stream) : []}
  <article
    class="stream"
    class:full
    data-testid="stream"
    data-stream={stream.name}
    data-state={stream.state}
  >
    <header class="stream-head">
      <h3 class="name mono">{stream.name}</h3>
      <span class="state" data-state={stream.state} data-testid="stream-state" title={stateTitle(stream)}>
        {stateLabel(stream)}
      </span>
    </header>
    <p class="meta">
      <span data-testid="stream-progress">{progressLabel(stream)}</span>
      {@render after(data, stream, "· after")}
      {#if next.length > 0}
        <span class="deps" data-testid="stream-unblocks">
          · unblocks
          {#each next as name (name)}<span class="dep mono">{name}</span>{/each}
        </span>
      {/if}
      {#if owner !== null}
        <span data-testid={owner.claimed ? "stream-claim" : "stream-owner"}>· {ownerLabel(stream)}</span>
      {/if}
    </p>
    {#if full}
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
    {/if}
    {#if fold.open.length > 0}
      <ol class={full ? "cards" : "rows"}>
        {#each fold.open as ticket (ticket.id)}
          <li>
            {#if full}{@render fullCard(stream, ticket)}{:else}{@render row(stream, ticket)}{/if}
          </li>
        {/each}
      </ol>
    {/if}
    {#if fold.finished.length > 0}
      <details class="fold" data-testid="streams-finished" open={searching}>
        <summary>{finishedLabel(fold.finished)}</summary>
        {@render rows(stream, fold.finished)}
      </details>
    {/if}
    {#if hidden !== null}<p class="hidden" data-testid="stream-hidden">{hidden}</p>{/if}
  </article>
{/snippet}

<section class="streams" class:narrow={shell.underRem(48)} data-testid="streams">
  {#if query.data && counts && query.data.streams.length > 0}
    <p class="summary" data-testid="streams-summary">
      <span class="chip">{count(query.data.streams.length, "stream")}</span>
      <span class="chip" data-state="ready">{counts.ready} ready</span>
      <span class="chip" data-state="active">{counts.active} active</span>
      <span class="chip">{counts.waiting} waiting</span>
      <span class="chip" data-state="done">{counts.done} done</span>
    </p>
  {/if}

  {#if query.error}
    <p class="error" data-testid="streams-error">{(query.error as Error).message}</p>
  {:else if !query.data || views.find.waiting}
    <p class="muted">Loading…</p>
  {:else if shown.nothing && query.data.streams.length > 0}
    <p class="muted nothing" data-testid="streams-nothing">
      Nothing matches these filters.
      <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" data-testid="streams-clear" onclick={() => views.clear()}>
        Clear
      </button>
    </p>
  {:else}
    {@const data = query.data}
    <div class="layout">
      <div class="steps" data-testid="streams-steps">
        {#if data.streams.length === 0}
          <p class="muted empty" data-testid="streams-empty">
            No streams yet. Agents write them with <code>ticket stream set</code>: ordered
            lists of todo tickets that run in parallel.
          </p>
        {:else if layout.steps.length === 0}
          <p class="muted" data-testid="streams-all-done">Every stream is done.</p>
        {:else if shown.steps.length === 0}
          <p class="muted" data-testid="streams-steps-hidden">No unfinished stream matches these filters.</p>
        {/if}
        {#each shown.steps as { index, streams } (index)}
          <section class="step" data-testid="streams-step" aria-labelledby={`streams-step-${index}`}>
            <div class="step-head">
              <h2 class="tk-section-label" id={`streams-step-${index}`}>{index === 0 ? "Ready now" : "Then"}</h2>
              {#if index === 0}
                <span class="hint">{count(streams.length, "stream")}{streams.length > 1 ? ", in parallel" : ""}</span>
              {/if}
            </div>
            <div class="grid">
              {#each streams as item (item.stream.name)}
                {@render streamCard(data, item)}
              {/each}
            </div>
          </section>
        {/each}
        {#if shown.done.length > 0}
          <details class="done" data-testid="streams-done">
            <summary>
              <span class="tk-section-label">Done</span>
              <span class="hint">{count(shown.done.length, "stream")} · {count(ticketCount(shown.done), "ticket")}</span>
            </summary>
            <div class="done-streams">
              {#each shown.done as item (item.stream.name)}
                {@render doneStream(data, item)}
              {/each}
            </div>
          </details>
        {/if}
      </div>
      <aside class="side" data-testid="streams-none" aria-label="Todo in no stream">
        <h2 class="tk-section-label">Todo in no stream</h2>
        {#if data.no_stream.length === 0}
          <p class="muted">Every todo ticket is in a stream.</p>
        {:else if shown.noStream.length === 0}
          <p class="muted">{data.no_stream.length} hidden by filters</p>
        {:else}
          <ul>
            {#each shown.noStream as ticket (ticket.id)}
              <li>
                <a href={href(ticket.id)} data-testid="streams-none-item" onclick={(event) => open(event, ticket.id)}>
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

  {#if peek.id !== null}
    <PeekDrawer code={projectCode} id={peek.id} {feed} onclose={peek.close} onopenticket={(id) => peek.show(id)} testid="streams-peek" />
  {/if}
</section>

<style>
  /* TCK-0101: type from .tk-section-label (tokens.css). */
  .streams {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
  }
  .summary {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1);
    margin: 0;
  }
  .chip {
    border: 1px solid var(--tk-border);
    border-radius: 999px;
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    padding: 1px 9px;
  }
  .chip[data-state="ready"] {
    border-color: var(--tk-accent);
    color: var(--tk-text);
  }
  .chip[data-state="active"] {
    border-color: var(--tk-status-doing);
  }
  .chip[data-state="done"] {
    border-color: var(--tk-status-done);
  }
  .muted {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-1) 0 0;
  }
  .hidden {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 0;
  }
  .nothing {
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
  }
  .error {
    color: var(--tk-danger);
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .empty code {
    font-family: var(--tk-font-mono);
  }
  .layout {
    align-items: flex-start;
    display: grid;
    gap: var(--tk-space-4);
    grid-template-columns: minmax(0, 1fr) 16rem;
  }
  .steps {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-5);
    min-width: 0;
  }
  .step {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
  }
  .step-head {
    align-items: baseline;
    display: flex;
    gap: var(--tk-space-2);
  }
  .step-head h2 {
    margin: 0;
  }
  .hint {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
  }
  .grid {
    align-items: start;
    display: grid;
    gap: var(--tk-space-3);
    grid-template-columns: repeat(auto-fit, minmax(min(16rem, 100%), 1fr));
  }
  .stream {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    /* A lone stream stops short of the peek drawer: its cards stay
       clickable beside it. Two 16rem columns, so one column is never cut. */
    max-width: 33rem;
    min-width: 0;
    padding: var(--tk-space-3);
  }
  .stream.full {
    background: var(--tk-surface);
  }
  .stream[data-state="ready"] {
    border-color: color-mix(in srgb, var(--tk-accent) 55%, var(--tk-border));
  }
  .stream[data-state="active"] {
    border-color: color-mix(in srgb, var(--tk-status-doing) 60%, var(--tk-border));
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
  .meta {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-1);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .deps {
    align-items: center;
    display: inline-flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1);
  }
  .dep {
    border: 1px solid var(--tk-border);
    border-radius: 4px;
    color: var(--tk-text);
    padding: 0 5px;
  }
  .dep.met {
    border-style: dashed;
    color: var(--tk-text-muted);
  }
  .check {
    color: var(--tk-status-done);
    margin-right: 3px;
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
  .rows,
  .side ul {
    display: flex;
    flex-direction: column;
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .cards,
  .side ul {
    gap: var(--tk-space-2);
  }
  .rows {
    gap: 2px;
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
  .card.peeked {
    outline: 2px solid var(--tk-accent);
    outline-offset: 1px;
  }
  .card.current {
    border-color: var(--tk-accent);
    box-shadow: inset 3px 0 0 var(--tk-accent);
  }
  .card.compact {
    align-items: center;
    background: none;
    border: none;
    flex-direction: row;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-xs);
    gap: 0 var(--tk-space-1);
    min-width: 0;
    padding: 1px 0;
  }
  .card.compact:hover .title {
    text-decoration: underline;
  }
  .card.compact .id {
    color: var(--tk-text-muted);
    flex: none;
  }
  /* TCK-ecm6: the zero basis keeps the title on the id's line however long
     it is; the blockers take the next line, under the id, and wrap. */
  .card.compact .title {
    flex: 1 1 0;
    font-size: var(--tk-font-size-xs);
    min-width: 0;
    overflow: hidden;
    overflow-wrap: normal;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .card.compact .who {
    color: var(--tk-text-muted);
    flex: none;
    max-width: 45%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .card.compact .blocked {
    box-sizing: border-box;
    flex: 0 0 100%;
    padding-left: calc(8px + var(--tk-space-1));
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
    flex: none;
    height: 8px;
    width: 8px;
  }
  .status,
  .flags {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
  }
  .next {
    color: var(--tk-accent);
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.05em;
    margin-left: auto;
    text-transform: uppercase;
  }
  .flags {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
  }
  .flags > * {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .blocked {
    color: var(--tk-danger);
    overflow-wrap: anywhere;
  }
  .title {
    font-size: var(--tk-font-size-sm);
    overflow-wrap: anywhere;
  }
  .done {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
  }
  summary {
    align-items: baseline;
    cursor: pointer;
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--tk-space-2);
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary::before {
    color: var(--tk-text-muted);
    content: "▸";
  }
  [open] > summary::before {
    content: "▾";
  }
  .done > summary {
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  .done-streams {
    padding: 0 var(--tk-space-3) var(--tk-space-2);
  }
  .done-stream {
    border-top: 1px solid var(--tk-border);
  }
  .done-stream > summary {
    padding: 5px 0;
  }
  .done-stream > .rows {
    padding: 0 0 var(--tk-space-2) var(--tk-space-4);
  }
  .done-name {
    font-size: var(--tk-font-size-sm);
    overflow-wrap: anywhere;
  }
  .fold > summary {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    padding: 2px 0;
  }
  .fold > .rows {
    padding-top: var(--tk-space-1);
  }
  .side {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    padding: var(--tk-space-3);
    position: sticky;
    top: var(--tk-space-3);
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
  .narrow .layout {
    grid-template-columns: minmax(0, 1fr);
  }
  .narrow .side {
    position: static;
  }
</style>
