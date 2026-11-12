<script lang="ts">
  // History route (/:code/history, TCK-0119) — the status timeline: one row
  // per ticket on a shared time axis, each status the ticket entered drawn
  // as a bar in its status color (a gantt of how work actually flowed).
  // The rendering rules live in lib/history.ts (pure + unit-tested); this
  // component owns the fetch, the URL-synced filters and the drawing.
  //
  // - One fetch (`GET /api/history`): every live ticket with its history;
  //   every filter is client-side, so changing one never refetches. SSE
  //   task/link events invalidate it (events/feed.svelte.ts).
  // - Plain DOM + CSS, no charting dependency (bundle discipline): a grid
  //   whose label column and axis row are sticky, bars absolutely placed
  //   by `x(t)` at the zoom's pixels-per-day. Tooltips are native titles.
  // - A row click opens the ticket in a peek drawer (the board's TCK-0111
  //   pattern, `?peek=<ID>`: opening pushes one history entry, Back or Esc
  //   closes); ⌘/ctrl/middle-click still open the detail page in a tab.
  // - The timeline runs about one screen past "now" and opens with "now"
  //   two-thirds across, so the latest bars never hug the right edge.
  // - The forecast row (TCK-0120; on by default, `?forecast=0` hides it)
  //   pins under the axis: when the in-scope todo + doing queue clears at the project's
  //   recent throughput — solid to p50, faded to p85.
  import { untrack } from "svelte";
  import { DropdownMenu } from "bits-ui";
  import Detail from "./Detail.svelte";
  import type { ProjectFeed } from "../events/feed.svelte.ts";
  import { historyList } from "../api/history.ts";
  import { useQuery, projectKey } from "../state/queries.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { absoluteStamp } from "../lib/questions.ts";
  import { statusColor, STATUS_ORDER } from "../lib/statusColor.ts";
  import {
    ALL_STATUSES,
    axisTicks,
    buildTimeline,
    clearHistoryFilters,
    DAY_MS,
    forecastQueue,
    formatDay,
    formatRate,
    formatDuration,
    groupTimelines,
    historyFilterCount,
    historyFiltersSearch,
    isDefaultStatuses,
    parseHistoryFilters,
    rangeFrom,
    rowInScope,
    rowStart,
    sortTimelines,
    summarize,
    timelineMatches,
    ZOOM_PX_PER_DAY,
    type HistoryFilters,
    type Segment,
    type Timeline,
  } from "../lib/history.ts";
  import type { HistoryData } from "../api/types.ts";

  let { code, feed: projectFeed }: { code: string; feed: ProjectFeed } = $props();
  const projectCode = untrack(() => code);

  const feed = useQuery<HistoryData>(projectKey(projectCode, "/api/history"), () => historyList());
  $effect(() => {
    feed.mounted = true;
    return () => {
      feed.mounted = false;
    };
  });

  // "Now" ticks once a minute so open bars keep growing on an idle page.
  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 60_000);
    return () => clearInterval(timer);
  });

  // --- filters (URL-synced, the board's pattern) -----------------------------------

  const filters = $state<HistoryFilters>(parseHistoryFilters(location.search));
  // The peeked ticket rides the URL beside the filters (the board's shape).
  let peekId = $state<string | null>(new URLSearchParams(location.search).get("peek"));

  function historyUrl(): string {
    const params = new URLSearchParams(historyFiltersSearch(filters));
    if (peekId !== null) params.set("peek", peekId);
    const search = params.toString();
    return `/${projectCode}/history${search ? `?${search}` : ""}`;
  }

  function syncUrl(): void {
    window.history.replaceState(null, "", historyUrl());
  }

  // --- peek drawer (the board's TCK-0111 pattern) -----------------------------------
  // Opening from closed PUSHES (Back closes it); swapping REPLACES; both
  // ask the embedded detail's leave guard first.
  let peekPushed = false;

  function showPeek(id: string): void {
    if (peekId === id) return;
    if (peekId !== null && !router.canLeave()) return;
    const opening = peekId === null;
    peekId = id;
    if (opening) {
      window.history.pushState(null, "", historyUrl());
      peekPushed = true;
    } else syncUrl();
  }

  function closePeek(): void {
    if (peekId === null || !router.canLeave()) return;
    peekId = null;
    if (peekPushed) {
      peekPushed = false;
      window.history.back();
    } else syncUrl();
  }

  function onPopState(): void {
    peekPushed = false;
    peekId = new URLSearchParams(location.search).get("peek");
    syncUrl();
  }

  function onKeydown(event: KeyboardEvent): void {
    if (event.key !== "Escape" || peekId === null || event.defaultPrevented) return;
    const el = event.target as Element | null;
    if (el?.closest("input, textarea, select, [contenteditable]")) return;
    event.preventDefault();
    closePeek();
  }

  function onRowClick(event: MouseEvent, id: string): void {
    if (!isPlainClick(event)) return; // ⌘/ctrl/middle: the href's new tab
    event.preventDefault();
    showPeek(id);
  }

  function toggleStatus(status: string, on: boolean): void {
    const next = on
      ? [...filters.statuses.filter((s) => s !== status), status]
      : filters.statuses.filter((s) => s !== status);
    setFilter("statuses", next);
  }

  const statusSummary = $derived(
    filters.statuses.length === 0
      ? "No statuses"
      : filters.statuses.length === ALL_STATUSES.length
        ? "All statuses"
        : ALL_STATUSES.filter((s) => filters.statuses.includes(s)).map((s) => statusLabel(s)).join(", "),
  );

  function setFilter<K extends keyof HistoryFilters>(key: K, value: HistoryFilters[K]): void {
    filters[key] = value;
    syncUrl();
  }

  function clearFilters(): void {
    Object.assign(filters, clearHistoryFilters(filters));
    syncUrl();
  }

  const filterCount = $derived(historyFilterCount(filters));

  // --- the model --------------------------------------------------------------------

  const rows = $derived(feed.data?.rows ?? []);
  const titleById = $derived(new Map(rows.map((row) => [row.id, row.title])));
  const themesInUse = $derived(
    [...new Set(rows.map((row) => row.theme).filter((theme): theme is string => !!theme))].sort(),
  );
  const releases = $derived(
    [...new Set(rows.map((row) => row.release).filter((release): release is number => release !== null))].sort(
      (a, b) => a - b,
    ),
  );
  const timelines = $derived(rows.map((row) => buildTimeline(row, now)));
  const shown = $derived(
    sortTimelines(
      timelines.filter((timeline) => timelineMatches(timeline, filters, now)),
      filters.sort,
    ),
  );
  const groups = $derived(groupTimelines(shown, filters.group));
  const summary = $derived(summarize(shown));
  const forecast = $derived(
    filters.forecast ? forecastQueue(timelines, (timeline) => rowInScope(timeline.row, filters), now) : null,
  );

  // --- geometry ---------------------------------------------------------------------

  const ppd = $derived(ZOOM_PX_PER_DAY[filters.zoom]);
  const domainStart = $derived.by(() => {
    const from = rangeFrom(filters.range, now);
    if (from !== null) return from;
    const starts = shown
      .map((timeline) => rowStart(timeline))
      .filter((start): start is number => start !== null);
    // A little air before the first bar.
    return (starts.length ? Math.min(...starts) : now - 30 * DAY_MS) - DAY_MS / 2;
  });
  // The visible track width (the chart minus its pinned label column).
  let chartWidth = $state(0);
  let labelWidth = $state(0);
  const viewport = $derived(Math.max(240, chartWidth - labelWidth));
  // About one screen of future past "now": the latest bars never hug the
  // right edge, and the track always fills the frame.
  // The forecast's p85 stays on the track, with a little air after it.
  const domainEnd = $derived(
    Math.max(now + (viewport / ppd) * DAY_MS, forecast?.p85 != null ? forecast.p85 + (viewport / ppd / 4) * DAY_MS : 0),
  );
  const trackWidth = $derived(
    Math.max(viewport, Math.ceil(((domainEnd - domainStart) / DAY_MS) * ppd)),
  );
  const ticks = $derived(axisTicks(domainStart, domainEnd, filters.zoom));

  // Open with "now" two-thirds across the visible track: recent activity
  // is what the page is for. Re-anchor when the zoom or the range changes
  // the geometry (or the chart first lays out) — never on a live refetch,
  // which would yank a reader scrolled into the past.
  let chartEl = $state<HTMLDivElement | null>(null);
  $effect(() => {
    void filters.zoom;
    void filters.range;
    const el = chartEl;
    if (!el || viewport <= 240) return;
    untrack(() => {
      el.scrollLeft = Math.max(0, x(now) - viewport * (2 / 3));
    });
  });

  function x(at: number): number {
    return ((at - domainStart) / DAY_MS) * ppd;
  }

  interface Placed {
    segment: Segment;
    left: number;
    width: number;
    clipped: boolean;
  }

  function place(segment: Segment): Placed | null {
    if (segment.end < domainStart) return null;
    const left = Math.max(0, x(segment.start));
    const right = x(segment.end);
    return { segment, left, width: Math.max(2, right - left), clipped: segment.start < domainStart };
  }

  function placed(timeline: Timeline): Placed[] {
    return timeline.segments
      .map(place)
      .filter((item): item is Placed => item !== null);
  }

  // --- labels -----------------------------------------------------------------------

  function statusLabel(status: string): string {
    return status.charAt(0).toUpperCase() + status.slice(1);
  }

  function segmentTitle(segment: Segment): string {
    const span = `${absoluteStamp(new Date(segment.start).toISOString())} → ${
      segment.open ? "now" : absoluteStamp(new Date(segment.end).toISOString())
    } · ${formatDuration(segment.end - segment.start)}`;
    return segment.status === null
      ? `Status unknown (before its history was recorded) · ${span}`
      : `${statusLabel(segment.status)} · ${span}`;
  }

  function rowTitle(timeline: Timeline): string {
    const lines = [`${timeline.row.id} · ${timeline.row.title}`];
    if (timeline.cycleMs !== null) lines.push(`Cycle time ${formatDuration(timeline.cycleMs)} (todo → close)`);
    else if (timeline.close !== null && timeline.row.recorded)
      lines.push("Cycle time unknown (no time in todo or doing was recorded)");
    else if (timeline.close === null && timeline.workStart !== null)
      lines.push(`In progress for ${formatDuration(now - timeline.workStart)}`);
    if (timeline.reopens > 0) lines.push(`Reopened ${timeline.reopens}×`);
    if (!timeline.row.recorded) lines.push("History not recorded (moves predate it)");
    return lines.join("\n");
  }

  function rowMetric(timeline: Timeline): string {
    if (timeline.cycleMs !== null) return formatDuration(timeline.cycleMs);
    if (timeline.close === null && timeline.workStart !== null) return formatDuration(now - timeline.workStart);
    return "";
  }

  function forecastTitle(f: NonNullable<typeof forecast>): string {
    const lines = [
      `Forecast: ${f.remaining} to finish (${f.todo} todo, ${f.doing} doing) in the current scope`,
      `Throughput ${formatRate(f.perDay)} per active day — ${f.completions} done over the last ${f.activeDays} active days (${f.spanDays} calendar days, idle days skipped), whole project`,
    ];
    if (f.p50 !== null && f.p85 !== null && f.remaining > 0)
      lines.push(`50% likely by ${formatDay(f.p50, now)}, 85% likely by ${formatDay(f.p85, now)}`);
    else if (f.remaining > 0) lines.push(`Not enough history: nothing was done in the last ${f.activeDays} active days`);
    lines.push("Monte Carlo over daily done counts; parents with children and cancels are left out");
    return lines.join("\n");
  }

  function groupLabel(key: string, label: string): string {
    if (filters.group === "parent" && key) {
      const title = titleById.get(key);
      return title ? `${key} · ${title}` : key;
    }
    return label;
  }

</script>

<svelte:window onpopstate={onPopState} onkeydown={onKeydown} />

<section class="history" data-testid="history">
  <header class="head">
    <h1 class="tk-page-title">History</h1>
    {#if feed.data}
      <p class="summary" data-testid="history-summary">
        {summary.count}
        {summary.count === 1 ? "ticket" : "tickets"} · {summary.closed} closed
        {#if summary.medianCycleMs !== null}
          · cycle time median <strong>{formatDuration(summary.medianCycleMs)}</strong>, p85
          <strong>{formatDuration(summary.p85CycleMs ?? summary.medianCycleMs)}</strong>
        {/if}
        {#if forecast && forecast.remaining > 0 && forecast.p50 !== null && forecast.p85 !== null}
          · forecast p50 <strong>{formatDay(forecast.p50, now)}</strong>, p85
          <strong>{formatDay(forecast.p85, now)}</strong>
        {/if}
      </p>
    {/if}
  </header>

  <div class="filters" role="group" aria-label="History filters" data-testid="history-filters">
    <input
      data-testid="history-filter-text"
      type="search"
      aria-label="Find"
      placeholder="Filter titles or IDs…"
      class:active={filters.q.length > 0}
      value={filters.q}
      oninput={(event) => setFilter("q", event.currentTarget.value)}
    />
    <!-- The current-status filter: a checkbox menu (stays open while
         picking). Default: todo and later. -->
    <span class="statuspick">
      <DropdownMenu.Root>
        <DropdownMenu.Trigger
          type="button"
          class={`status-trigger${isDefaultStatuses(filters.statuses) ? "" : " active"}`}
          data-testid="history-filter-status"
          aria-label={`Status: ${statusSummary}`}
          title="Show tickets currently in these statuses"
        >
          <span class="status-trigger-text">{statusSummary}</span>
        </DropdownMenu.Trigger>
        <DropdownMenu.Content
          class="status-menu"
          data-testid="history-status-menu"
          align="start"
          sideOffset={4}
          loop
        >
          {#each ALL_STATUSES as status (status)}
            <DropdownMenu.CheckboxItem
              class="status-item"
              closeOnSelect={false}
              checked={filters.statuses.includes(status)}
              onCheckedChange={(on) => toggleStatus(status, on)}
              data-testid={`history-status-${status}`}
            >
              {#snippet children({ checked })}
                <span class="check" aria-hidden="true">{checked ? "✓" : ""}</span>
                <span class="swatch" style:background={statusColor(status)}></span>
                {statusLabel(status)}
              {/snippet}
            </DropdownMenu.CheckboxItem>
          {/each}
        </DropdownMenu.Content>
      </DropdownMenu.Root>
    </span>
    <select
      data-testid="history-filter-theme"
      aria-label="Theme"
      class:active={filters.theme !== null}
      value={filters.theme ?? ""}
      onchange={(event) => setFilter("theme", event.currentTarget.value || null)}
    >
      <option value="">All themes</option>
      {#each themesInUse as theme (theme)}
        <option value={theme}>{theme}</option>
      {/each}
    </select>
    <select
      data-testid="history-filter-release"
      aria-label="Release"
      class:active={filters.release !== null}
      value={filters.release === null ? "" : String(filters.release)}
      onchange={(event) =>
        setFilter("release", event.currentTarget.value === "" ? null : Number(event.currentTarget.value))}
    >
      <option value="">All releases</option>
      {#each releases as release (release)}
        <option value={String(release)}>{`R${release}`}</option>
      {/each}
    </select>
    <select
      data-testid="history-filter-range"
      aria-label="Time range"
      class:active={filters.range !== "90d"}
      value={filters.range}
      onchange={(event) => setFilter("range", event.currentTarget.value as HistoryFilters["range"])}
    >
      <option value="7d">Last 7 days</option>
      <option value="30d">Last 30 days</option>
      <option value="90d">Last 90 days</option>
      <option value="365d">Last year</option>
      <option value="all">All time</option>
    </select>
    <select
      data-testid="history-filter-mode"
      aria-label="Which tickets"
      class:active={filters.mode !== "active"}
      value={filters.mode}
      onchange={(event) => setFilter("mode", event.currentTarget.value as HistoryFilters["mode"])}
    >
      <option value="active">Active in range</option>
      <option value="closed">Closed in range</option>
    </select>
    {#if filters.parent}
      <span class="parent-filter" data-testid="history-filter-parent">
        <span title={titleById.get(filters.parent) ?? filters.parent}>Children of {filters.parent}</span>
        <button
          type="button"
          aria-label={`Remove the children-of-${filters.parent} filter`}
          title="Remove this filter"
          onclick={() => setFilter("parent", null)}>×</button
        >
      </span>
    {/if}
    {#if filterCount > 0}
      <span class="filter-count" data-testid="history-filter-count">
        {filterCount}
        {filterCount === 1 ? "filter" : "filters"}
      </span>
      <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" data-testid="history-filter-clear" onclick={clearFilters}>
        Clear
      </button>
    {/if}
    <span class="spacer"></span>
    <select
      data-testid="history-sort"
      aria-label="Sort"
      value={filters.sort}
      onchange={(event) => setFilter("sort", event.currentTarget.value as HistoryFilters["sort"])}
    >
      <option value="start">Sort by start</option>
      <option value="closed">Sort by close</option>
      <option value="id">Sort by ID</option>
    </select>
    <select
      data-testid="history-group"
      aria-label="Group"
      value={filters.group}
      onchange={(event) => setFilter("group", event.currentTarget.value as HistoryFilters["group"])}
    >
      <option value="none">No grouping</option>
      <option value="theme">Group by theme</option>
      <option value="parent">Group by parent</option>
    </select>
    <button
      type="button"
      class="tk-btn tk-btn-ghost tk-btn-sm forecast-toggle"
      data-testid="history-forecast-toggle"
      aria-pressed={filters.forecast}
      title="Project when the todo + doing queue clears, from recent throughput"
      onclick={() => setFilter("forecast", !filters.forecast)}>Forecast</button
    >
    <span class="viewswitch" role="group" aria-label="Zoom">
      {#each ["hour", "day", "week", "month"] as const as level (level)}
        <button
          type="button"
          class="tk-btn tk-btn-ghost tk-btn-sm"
          data-testid={`history-zoom-${level}`}
          aria-pressed={filters.zoom === level}
          onclick={() => setFilter("zoom", level)}>{statusLabel(level)}</button
        >
      {/each}
    </span>
  </div>

  <ul class="legend" aria-label="Legend" data-testid="history-legend">
    {#each STATUS_ORDER as status (status)}
      <li><span class="swatch" style:background={statusColor(status)}></span>{statusLabel(status)}</li>
    {/each}
    <li><span class="swatch unknown"></span>Unknown</li>
    <li><span class="diamond" style:background={statusColor("done")}></span>Closed</li>
  </ul>

  {#if feed.error && !feed.data}
    <p class="error" data-testid="history-error">{(feed.error as Error).message}</p>
  {:else if !feed.data}
    <div class="loading" role="status" data-testid="history-loading">
      <p class="sr">Loading…</p>
      {#each [0, 1, 2, 3, 4] as bone (bone)}
        <div class="tk-skel-line bone"></div>
      {/each}
    </div>
  {:else if rows.length === 0}
    <p class="empty" data-testid="history-empty">No tickets yet.</p>
  {:else if shown.length === 0}
    <div class="empty" data-testid="history-empty">
      <p>Nothing matches these filters.</p>
      {#if filterCount > 0}
        <button type="button" class="tk-btn tk-btn-secondary tk-btn-sm" onclick={clearFilters}>Clear filters</button>
      {/if}
    </div>
  {:else}
    <div class="chart" data-testid="history-chart" bind:this={chartEl} bind:clientWidth={chartWidth}>
      <div class="grid" style:grid-template-columns={`var(--label-w) ${trackWidth}px`}>
        <!-- One gridline layer for the whole body (not per row): the hour
             zoom draws thousands of ticks. Under the bars, over nothing. -->
        <div class="gridlayer" aria-hidden="true" style:width={`${trackWidth}px`}>
          {#each ticks as tick (tick.at)}
            <span class="gridline" class:major={tick.major} style:left={`${x(tick.at)}px`}></span>
          {/each}
          <span class="today" style:left={`${x(now)}px`}></span>
        </div>
        <div class="corner" bind:clientWidth={labelWidth}>Ticket</div>
        <div class="axis" aria-hidden="true">
          {#each ticks as tick (tick.at)}
            <span class="tick" class:major={tick.major} style:left={`${x(tick.at)}px`}>{tick.label}</span>
          {/each}
        </div>
        {#if forecast}
          {@const f = forecast}
          <div class="label forecast-label" title={forecastTitle(f)} data-testid="history-forecast">
            <span class="dot forecast-dot"></span>
            <span class="id">Forecast</span>
            <span class="title" data-testid="history-forecast-text"
              >{f.remaining} to go · {formatRate(f.perDay)}</span
            >
            <span class="metric"
              >{#if f.remaining === 0}clear{:else if f.p50 !== null}p50 {formatDay(f.p50, now)}{/if}</span
            >
          </div>
          <div class="track forecast-track" data-testid="history-forecast-track">
            {#if f.remaining > 0 && f.p50 !== null && f.p85 !== null}
              <span
                class="bar forecast-bar"
                data-testid="history-forecast-p50"
                style:left={`${x(now)}px`}
                style:width={`${Math.max(2, x(f.p50) - x(now))}px`}
                title={`Now → ${formatDay(f.p50, now)} · 50% likely done by then`}
              ></span>
              <span
                class="bar forecast-bar faded"
                data-testid="history-forecast-p85"
                style:left={`${x(f.p50)}px`}
                style:width={`${Math.max(2, x(f.p85) - x(f.p50))}px`}
                title={`${formatDay(f.p50, now)} → ${formatDay(f.p85, now)} · 85% likely done by then`}
              ></span>
            {:else if f.remaining > 0}
              <span class="forecast-note" style:left={`${x(now) + 6}px`}>Not enough history</span>
            {/if}
          </div>
        {/if}
        {#each groups as group (group.key)}
          {#if filters.group !== "none"}
            <div class="group-label" data-testid="history-group-label">
              {groupLabel(group.key, group.label)} <span class="count">{group.timelines.length}</span>
            </div>
            <div class="group-track"></div>
          {/if}
          {#each group.timelines as timeline (timeline.row.id)}
            <a
              class="label"
              class:peeked={peekId === timeline.row.id}
              href={`/${projectCode}/t/${timeline.row.id}`}
              title={rowTitle(timeline)}
              data-testid="history-row"
              data-id={timeline.row.id}
              aria-current={peekId === timeline.row.id ? "true" : undefined}
              onclick={(event) => onRowClick(event, timeline.row.id)}
            >
              <span class="dot" style:background={statusColor(timeline.row.status)}></span>
              <span class="id">{timeline.row.id}</span>
              <span class="title">{timeline.row.title}</span>
              <span class="metric">{rowMetric(timeline)}</span>
            </a>
            <div class="track" class:peeked={peekId === timeline.row.id} data-testid="history-track">
              {#each placed(timeline) as item (item.segment.start)}
                <span
                  class="bar"
                  class:pre={item.segment.pre}
                  class:unknown={item.segment.status === null}
                  class:open={item.segment.open}
                  class:clipped={item.clipped}
                  data-testid="history-bar"
                  data-status={item.segment.status ?? "unknown"}
                  style:left={`${item.left}px`}
                  style:width={`${item.width}px`}
                  style:background={item.segment.status === null ? undefined : statusColor(item.segment.status)}
                  title={segmentTitle(item.segment)}
                ></span>
              {/each}
              {#if timeline.close && timeline.close.at >= domainStart}
                <span
                  class="diamond marker"
                  data-testid="history-close"
                  data-status={timeline.close.status}
                  style:left={`${x(timeline.close.at)}px`}
                  style:background={statusColor(timeline.close.status)}
                  title={`${statusLabel(timeline.close.status)} · ${absoluteStamp(new Date(timeline.close.at).toISOString())}`}
                ></span>
              {/if}
            </div>
          {/each}
        {/each}
      </div>
    </div>
  {/if}

  {#if peekId !== null}
    <!-- The board's peek drawer (TCK-0111), floating over the timeline. -->
    <aside class="peek" data-testid="history-peek" aria-label={`Peek ${peekId}`}>
      <div class="peek-bar">
        <a
          class="tk-btn tk-btn-ghost tk-btn-sm"
          href={`/${projectCode}/t/${encodeURIComponent(peekId)}`}
          data-testid="history-peek-full"
          onclick={(event) => {
            if (!isPlainClick(event)) return;
            event.preventDefault();
            if (peekId) router.go(`/${projectCode}/t/${encodeURIComponent(peekId)}`);
          }}
        >Open full page ↗</a>
        <button
          type="button"
          class="tk-btn tk-btn-ghost tk-btn-sm"
          data-testid="history-peek-close"
          aria-label="Close peek"
          title="Close (Esc)"
          onclick={closePeek}
        >✕</button>
      </div>
      {#key peekId}
        <Detail code={projectCode} id={peekId} feed={projectFeed} embedded />
      {/key}
    </aside>
  {/if}
</section>

<style>
  .history {
    --label-w: 22rem;
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
    min-height: 0;
  }
  .head {
    align-items: baseline;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-3);
  }
  .head h1 {
    margin: 0;
  }
  .summary {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .summary strong {
    color: var(--tk-text);
    font-weight: 600;
  }
  .filters {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
  }
  .filters select,
  .filters input[type="search"] {
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  .filters input[type="search"] {
    width: 13rem;
  }
  .filters select {
    padding-right: var(--tk-select-pad-end);
  }
  .filters .active {
    border-color: var(--tk-accent);
  }
  .filter-count {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    white-space: nowrap;
  }
  .spacer {
    flex: 1 1 0;
  }
  .viewswitch {
    display: inline-flex;
    gap: 2px;
  }
  .viewswitch [aria-pressed="true"] {
    background: var(--tk-surface);
    border-color: var(--tk-border);
    color: var(--tk-text);
  }
  /* The status trigger reads like the selects beside it. */
  .statuspick :global(.status-trigger) {
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    max-width: 16rem;
    padding: var(--tk-space-1) var(--tk-select-pad-end) var(--tk-space-1) var(--tk-space-2);
    text-align: left;
    /* The selects' drawn chevron (tokens.css), so the row reads as one. */
    background-image:
      linear-gradient(45deg, transparent 50%, var(--tk-text-muted) 50%),
      linear-gradient(135deg, var(--tk-text-muted) 50%, transparent 50%);
    background-position:
      calc(100% - 15px) calc(50% + 1px),
      calc(100% - 10px) calc(50% + 1px);
    background-repeat: no-repeat;
    background-size: 5px 5px;
  }
  .statuspick :global(.status-trigger.active) {
    border-color: var(--tk-accent);
  }
  .status-trigger-text {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global(.status-menu) {
    background: var(--tk-surface-raised);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    box-shadow: var(--tk-shadow-pop);
    display: flex;
    flex-direction: column;
    min-width: 10rem;
    padding: var(--tk-space-1);
    z-index: 30;
  }
  :global(.status-menu .status-item) {
    align-items: center;
    border-radius: var(--tk-radius);
    cursor: pointer;
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  :global(.status-menu .status-item[data-highlighted]) {
    background: var(--tk-bg);
  }
  :global(.status-menu .check) {
    color: var(--tk-accent);
    display: inline-block;
    text-align: center;
    width: 1em;
  }
  .parent-filter {
    align-items: center;
    border: 1px solid var(--tk-accent);
    border-radius: var(--tk-radius);
    display: inline-flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
    padding: 2px var(--tk-space-2);
  }
  .parent-filter button {
    background: none;
    border: 0;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    padding: 0 2px;
  }
  .legend {
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-3);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .legend li {
    align-items: center;
    display: inline-flex;
    gap: var(--tk-space-1);
  }
  .swatch {
    border-radius: 2px;
    display: inline-block;
    height: 10px;
    width: 18px;
  }
  .swatch.unknown,
  .bar.unknown {
    background: repeating-linear-gradient(135deg, var(--tk-border) 0 3px, transparent 3px 7px);
    box-shadow: inset 0 0 0 1px var(--tk-border);
  }
  .diamond {
    display: inline-block;
    height: 9px;
    transform: rotate(45deg);
    width: 9px;
  }

  /* --- the chart: label column + axis row stay put while the tracks
     scroll both ways. */
  .chart {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    max-height: calc(100vh - 15rem);
    min-height: 12rem;
    overflow: auto;
  }
  .grid {
    display: grid;
    position: relative;
    width: max-content;
  }
  /* The single gridline layer: the track column's width, the whole body
     tall, painted under the rows (tracks are transparent). */
  .gridlayer {
    bottom: 0;
    left: var(--label-w);
    pointer-events: none;
    position: absolute;
    top: 28px;
  }
  .corner,
  .axis {
    background: var(--tk-surface);
    border-bottom: 1px solid var(--tk-border);
    height: 28px;
    position: sticky;
    top: 0;
    z-index: 3;
  }
  .corner {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    left: 0;
    line-height: 28px;
    padding: 0 var(--tk-space-3);
    z-index: 4;
  }
  .axis {
    position: sticky;
  }
  .tick {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    line-height: 28px;
    padding-left: 4px;
    position: absolute;
    top: 0;
    white-space: nowrap;
  }
  .tick.major {
    color: var(--tk-text);
    font-weight: 600;
  }
  .label,
  .group-label {
    background: var(--tk-surface);
    border-right: 1px solid var(--tk-border);
    left: 0;
    position: sticky;
    /* Above the tracks' bars and markers, which slide under it. */
    z-index: 2;
  }
  .label {
    align-items: center;
    color: var(--tk-text);
    display: grid;
    gap: var(--tk-space-2);
    grid-template-columns: 8px auto minmax(0, 1fr) auto;
    height: 28px;
    padding: 0 var(--tk-space-3);
    text-decoration: none;
  }
  .label:hover,
  .label.peeked {
    background: var(--tk-bg);
  }
  /* Row tints stay translucent so the gridlines show through. */
  .label:hover + .track,
  .track.peeked {
    background: color-mix(in srgb, var(--tk-accent) 6%, transparent);
  }
  .label.peeked {
    box-shadow: inset 3px 0 0 var(--tk-accent);
  }
  .dot {
    border-radius: 50%;
    height: 8px;
    width: 8px;
  }
  .id {
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
  }
  .title {
    font-size: var(--tk-font-size-sm);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .metric {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    font-variant-numeric: tabular-nums;
  }
  .group-label {
    border-top: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    font-weight: 600;
    line-height: 24px;
    overflow: hidden;
    padding: 0 var(--tk-space-3);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .group-label .count {
    font-weight: 400;
  }
  .group-track {
    border-top: 1px solid var(--tk-border);
  }
  .track {
    height: 28px;
    position: relative;
  }
  .gridline {
    border-left: 1px solid var(--tk-border);
    bottom: 0;
    opacity: 0.45;
    position: absolute;
    top: 0;
  }
  .gridline.major {
    opacity: 1;
  }
  .bar {
    border-radius: 3px;
    height: 14px;
    position: absolute;
    top: 7px;
  }
  .bar.pre {
    opacity: 0.4;
  }
  .bar.clipped {
    border-bottom-left-radius: 0;
    border-top-left-radius: 0;
  }
  /* An open status runs on: its right end fades instead of stopping. */
  .bar.open {
    border-bottom-right-radius: 0;
    border-top-right-radius: 0;
    mask-image: linear-gradient(to right, #000 calc(100% - 14px), transparent);
  }
  .marker {
    margin-left: -5px;
    position: absolute;
    top: 9.5px;
    z-index: 1;
  }
  /* The forecast row pins under the axis while the rows scroll. */
  .forecast-label,
  .forecast-track {
    background: var(--tk-surface);
    border-bottom: 1px solid var(--tk-border);
    position: sticky;
    top: 28px;
  }
  .forecast-label {
    z-index: 4;
  }
  .forecast-track {
    z-index: 3;
  }
  .forecast-dot {
    background: var(--tk-accent);
  }
  .forecast-bar {
    background: var(--tk-accent);
  }
  .forecast-bar:first-child {
    border-bottom-right-radius: 0;
    border-top-right-radius: 0;
  }
  .forecast-bar.faded {
    border-bottom-left-radius: 0;
    border-top-left-radius: 0;
    opacity: 0.35;
  }
  .forecast-note {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    line-height: 28px;
    position: absolute;
    white-space: nowrap;
  }
  .forecast-toggle[aria-pressed="true"] {
    background: var(--tk-surface);
    border-color: var(--tk-accent);
    color: var(--tk-text);
  }
  .today {
    border-left: 1px dashed var(--tk-accent);
    bottom: 0;
    position: absolute;
    top: 0;
  }
  /* The peek drawer — the board's TCK-0111 panel. */
  .peek {
    background: var(--tk-bg);
    border-left: 1px solid var(--tk-border);
    bottom: 0;
    box-shadow: -8px 0 24px rgb(0 0 0 / 0.12);
    overflow-y: auto;
    padding: 0 var(--tk-space-5) var(--tk-space-5);
    position: fixed;
    right: 0;
    top: 0;
    width: min(44rem, 92vw);
    z-index: 40;
  }
  .peek-bar {
    background: var(--tk-bg);
    display: flex;
    gap: var(--tk-space-2);
    justify-content: flex-end;
    padding: var(--tk-space-3) 0;
    position: sticky;
    top: 0;
    z-index: 1;
  }
  .loading {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
  }
  .bone {
    height: 20px;
  }
  .sr {
    clip: rect(0 0 0 0);
    height: 1px;
    overflow: hidden;
    position: absolute;
    width: 1px;
  }
  .empty {
    color: var(--tk-text-muted);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    align-items: flex-start;
  }
  .empty p {
    margin: 0;
  }
  .error {
    color: var(--tk-danger);
  }
  @media (max-width: 48rem) {
    .history {
      --label-w: 10rem;
    }
    .label {
      grid-template-columns: 8px minmax(0, 1fr);
    }
    .label .title,
    .label .metric {
      display: none;
    }
    .spacer {
      display: none;
    }
    .peek {
      padding: 0 var(--tk-space-4) var(--tk-space-4);
      width: 100vw;
    }
  }
</style>
