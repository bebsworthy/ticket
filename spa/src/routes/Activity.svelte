<script lang="ts" module>
  /** How many entries a filter's list shows, by query key: Back from a
   * ticket finds the list as long as it was. */
  const wanted = new Map<string, number>();
</script>

<script lang="ts">
  // Activity route (/:code/activity, TCK-9trw) — who did what in this
  // project, newest first, under the reader's own days. The filters ride the
  // URL (replaceState). "Show more" makes the list longer, and a live event
  // fetches what is shown again (events/feed.svelte.ts).
  import { untrack } from "svelte";
  import { activityList } from "../api/activity.ts";
  import type { ActivityData, ActivityKind } from "../api/types.ts";
  import {
    activityDays,
    activitySearch,
    AGENTS,
    dayLabel,
    KINDS,
    localTime,
    PAGE,
    parseActivityFilters,
    type ActivityFilters,
    type ActivityLink,
  } from "../lib/activity.ts";
  import { actorText } from "../lib/actor.ts";
  import { absoluteStamp } from "../lib/questions.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { currentTime } from "../state/now.svelte.ts";
  import { projectKey, refetch, trackMounted, useQuery, type QueryEntry } from "../state/queries.svelte.ts";

  let { code }: { code: string } = $props();
  const projectCode = untrack(() => code); // captured once (remount-per-nav)

  function queryOf(filters: ActivityFilters): QueryEntry<ActivityData> {
    const key = projectKey(projectCode, `/api/activity${activitySearch(filters)}`);
    const { kind, actor } = filters;
    return useQuery<ActivityData>(key, () =>
      activityList(projectCode, { kind: kind ?? undefined, actor: actor ?? undefined }, wanted.get(key) ?? PAGE),
    );
  }

  let filters = $state.raw(parseActivityFilters(location.search));
  let query = $state.raw(untrack(() => queryOf(filters)));
  $effect(() => {
    const shown = query;
    trackMounted(shown, true);
    return () => trackMounted(shown, false);
  });

  function show(next: ActivityFilters): void {
    filters = next;
    query = queryOf(next);
  }

  function set(change: Partial<ActivityFilters>): void {
    show({ ...filters, ...change });
    history.replaceState(history.state, "", `${location.pathname}${activitySearch(filters)}`);
  }

  // A history step that stays on this page: the router leaves it to us.
  function onPopState(): void {
    if (router.route.name !== "activity" || router.route.code !== projectCode) return;
    const next = parseActivityFilters(location.search);
    if (activitySearch(next) !== activitySearch(filters)) show(next);
  }

  // Who "me" is: every answer says it, so it is known while another loads.
  let me = $state<string | null>(null);
  $effect(() => {
    if (query.data) me = query.data.actor ?? null;
  });

  const days = $derived(query.data ? activityDays(query.data.rows, projectCode) : []);
  const filtered = $derived(filters.kind !== null || filters.actor !== null);

  let growing = $state(false);
  async function more(): Promise<void> {
    if (growing) return;
    const { key } = query;
    growing = true;
    wanted.set(key, (query.data?.rows.length ?? 0) + PAGE);
    await refetch(key);
    growing = false;
  }

  function open(event: MouseEvent, href: string): void {
    if (!isPlainClick(event)) return; // ⌘/ctrl/middle: the href's new tab
    event.preventDefault();
    router.go(href);
  }
</script>

<svelte:window onpopstate={onPopState} />

{#snippet link(target: ActivityLink)}
  {#if target.href !== null}
    {@const href = target.href}
    <a {href} onclick={(event) => open(event, href)}>{target.text}</a>
  {:else}
    {target.text}
  {/if}
{/snippet}

<section class="activity" data-testid="activity">
  <div class="head">
    <h1 class="tk-page-title">Activity</h1>
    <div class="filters" role="group" aria-label="Filters">
      <select
        data-testid="activity-kind"
        aria-label="Kind"
        class:active={filters.kind !== null}
        value={filters.kind ?? ""}
        onchange={(event) => set({ kind: (event.currentTarget.value || null) as ActivityKind | null })}
      >
        <option value="">Everything</option>
        {#each KINDS as kind (kind.value)}
          <option value={kind.value}>{kind.label}</option>
        {/each}
      </select>
      <select
        data-testid="activity-actor"
        aria-label="Who"
        class:active={filters.actor !== null}
        value={filters.actor ?? ""}
        onchange={(event) => set({ actor: event.currentTarget.value || null })}
      >
        <option value="">Everyone</option>
        <option value={AGENTS}>Only agents</option>
        {#if me !== null}<option value={me}>Only me</option>{/if}
        {#if filters.actor !== null && filters.actor !== AGENTS && filters.actor !== me}
          <option value={filters.actor}>{actorText(filters.actor)}</option>
        {/if}
      </select>
    </div>
  </div>

  {#if query.error}
    <p class="error" role="alert" data-testid="activity-error">{(query.error as Error).message}</p>
  {/if}
  {#each query.data?.notes ?? [] as note (note)}
    <p class="muted" data-testid="activity-note">Not shown: {note}</p>
  {/each}

  {#if query.data}
    {#each days as day (day.day)}
      <section class="day" aria-labelledby={`day-${day.day}`} data-testid="activity-day" data-day={day.day}>
        <h2 id={`day-${day.day}`}>{dayLabel(day.day, currentTime())}</h2>
        <ol>
          {#each day.rows as row (row.key)}
            <li data-testid="activity-row" data-kind={row.kind}>
              <time datetime={row.at} title={absoluteStamp(row.at)}>{localTime(row.at)}</time>
              <div class="what">
                <p class="line">
                  {#if row.actor !== null}
                    <span class="actor" title={actorText(row.actor)}>{actorText(row.actor, true)}</span>
                  {/if}
                  <span class="verb" class:first={row.actor === null}>{row.verb}</span>
                  {#if row.ticket}
                    {@const ticket = row.ticket}
                    <a class="ticket" href={ticket.href} onclick={(event) => open(event, ticket.href)}
                      ><span class="id">{ticket.id}</span> {ticket.title}</a
                    >
                    {#if ticket.deleted}<span class="muted">(deleted)</span>{/if}
                  {:else if row.document}
                    {@render link(row.document)}
                  {/if}
                  {row.rest}
                </p>
                {#each row.subject as subject, index (index)}
                  <p class="subject">{@render link(subject)}</p>
                {/each}
                {#each row.notes as note, index (index)}
                  <p class="note">{note}</p>
                {/each}
              </div>
            </li>
          {/each}
        </ol>
      </section>
    {:else}
      <p class="muted" data-testid="activity-none">
        {filtered ? "Nothing matches these filters." : "Nothing has happened yet."}
        {#if filtered}
          <button
            type="button"
            class="tk-btn tk-btn-ghost tk-btn-sm"
            data-testid="activity-clear"
            onclick={() => set({ kind: null, actor: null })}>Clear</button
          >
        {/if}
      </p>
    {/each}
    {#if query.data.next !== null}
      <button
        type="button"
        class="tk-btn tk-btn-secondary more"
        data-testid="activity-more"
        disabled={growing}
        onclick={() => void more()}>Show more</button
      >
    {/if}
  {:else if !query.error}
    <p class="muted">Loading…</p>
  {/if}
</section>

<style>
  .activity {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-4);
    max-width: 56rem;
  }
  .head,
  .filters {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
  }
  .filters {
    margin-left: auto;
  }
  select {
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    max-width: 100%;
    padding: var(--tk-space-1) var(--tk-select-pad-end) var(--tk-space-1) var(--tk-space-2);
  }
  select.active {
    border-color: var(--tk-accent);
  }
  p,
  ol,
  h2 {
    margin: 0;
    padding: 0;
  }
  h2 {
    border-bottom: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    font-weight: 600;
    padding-bottom: var(--tk-space-1);
  }
  ol {
    list-style: none;
  }
  li {
    display: grid;
    gap: 0 var(--tk-space-3);
    grid-template-columns: 2.75rem minmax(0, 1fr);
    padding: var(--tk-space-2) 0;
  }
  li + li {
    border-top: 1px solid color-mix(in srgb, var(--tk-border) 50%, transparent);
  }
  time {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    font-variant-numeric: tabular-nums;
  }
  .what,
  .line,
  .subject,
  .note {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .actor {
    font-weight: 600;
  }
  .verb.first {
    display: inline-block;
  }
  .verb.first::first-letter {
    text-transform: uppercase;
  }
  a {
    color: inherit;
    text-decoration: none;
  }
  a:hover {
    text-decoration: underline;
  }
  .ticket,
  .line > a {
    color: var(--tk-accent);
  }
  .id {
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
  }
  .subject,
  .note {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
  }
  .note {
    border-left: 2px solid var(--tk-border);
    margin-top: 2px;
    padding-left: var(--tk-space-2);
    white-space: pre-line;
  }
  .muted {
    color: var(--tk-text-muted);
  }
  .error {
    color: var(--tk-danger);
  }
  .more {
    align-self: flex-start;
  }
  @media (max-width: 48rem) {
    .filters {
      margin-left: 0;
      width: 100%;
    }
    .filters select {
      flex: 1;
      min-height: 40px;
      min-width: 0;
    }
  }
</style>
