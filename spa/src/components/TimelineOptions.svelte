<script lang="ts">
  // The timeline's own options in the filter row (TCK-jg75): the status
  // pick, the range and the zoom stay in the row; which tickets, sort,
  // grouping, forecast and the legend live in the Display menu
  // (q-5p331y0), whose button is marked while "which tickets" narrows.
  import { DropdownMenu, Popover } from "bits-ui";
  import { ALL_STATUSES, isDefaultStatuses, type TimelineOptions } from "../lib/history.ts";
  import { STATUS_ORDER, statusColor } from "../lib/statusColor.ts";
  import { views } from "../lib/ticketViews.svelte.ts";

  const options = $derived(views.options);

  const label = (word: string): string => word.charAt(0).toUpperCase() + word.slice(1);

  const statusSummary = $derived(
    options.statuses.length === 0
      ? "No statuses"
      : options.statuses.length === ALL_STATUSES.length
        ? "All statuses"
        : ALL_STATUSES.filter((s) => options.statuses.includes(s)).map(label).join(", "),
  );

  function toggleStatus(status: string, on: boolean): void {
    const rest = options.statuses.filter((s) => s !== status);
    views.setOption("statuses", on ? [...rest, status] : rest);
  }

  const picked = (event: Event): string => (event.currentTarget as HTMLSelectElement).value;
</script>

<!-- The current-status filter: a checkbox menu (stays open while picking).
     Default: todo and later. -->
<span class="statuspick">
  <DropdownMenu.Root>
    <DropdownMenu.Trigger
      type="button"
      class={`status-trigger${isDefaultStatuses(options.statuses) ? "" : " active"}`}
      data-testid="history-filter-status"
      aria-label={`Status: ${statusSummary}`}
      title="Show tickets currently in these statuses"
    >
      <span class="status-trigger-text">{statusSummary}</span>
    </DropdownMenu.Trigger>
    <DropdownMenu.Content class="status-menu" data-testid="history-status-menu" align="start" sideOffset={4} loop>
      {#each ALL_STATUSES as status (status)}
        <DropdownMenu.CheckboxItem
          class="status-item"
          closeOnSelect={false}
          checked={options.statuses.includes(status)}
          onCheckedChange={(on) => toggleStatus(status, on)}
          data-testid={`history-status-${status}`}
        >
          {#snippet children({ checked })}
            <span class="check" aria-hidden="true">{checked ? "✓" : ""}</span>
            <span class="swatch" style:background={statusColor(status)}></span>
            {label(status)}
          {/snippet}
        </DropdownMenu.CheckboxItem>
      {/each}
    </DropdownMenu.Content>
  </DropdownMenu.Root>
</span>
<select
  data-testid="history-filter-range"
  aria-label="Time range"
  class:active={options.range !== "90d"}
  value={options.range}
  onchange={(event) => views.setOption("range", picked(event) as TimelineOptions["range"])}
>
  <option value="7d">Last 7 days</option>
  <option value="30d">Last 30 days</option>
  <option value="90d">Last 90 days</option>
  <option value="365d">Last year</option>
  <option value="all">All time</option>
</select>
<span class="viewswitch" role="group" aria-label="Zoom">
  {#each ["hour", "day", "week", "month"] as const as level (level)}
    <button
      type="button"
      class="tk-btn tk-btn-ghost tk-btn-sm"
      data-testid={`history-zoom-${level}`}
      aria-pressed={options.zoom === level}
      onclick={() => views.setOption("zoom", level)}>{label(level)}</button
    >
  {/each}
</span>
<span class="display">
  <Popover.Root>
    <Popover.Trigger
      type="button"
      class={`tk-btn tk-btn-secondary tk-btn-sm display-trigger${options.mode === "active" ? "" : " active"}`}
      data-testid="history-display"
      title="Which tickets, sort, grouping, forecast and the legend"
    >
      Display <span aria-hidden="true">▾</span>
    </Popover.Trigger>
    <Popover.Content
      class="display-menu"
      data-testid="history-display-menu"
      aria-label="Display options"
      align="end"
      sideOffset={4}
    >
      <label>
        <span>Tickets</span>
        <select
          data-testid="history-filter-mode"
          class:active={options.mode !== "active"}
          value={options.mode}
          onchange={(event) => views.setOption("mode", picked(event) as TimelineOptions["mode"])}
        >
          <option value="active">Active in range</option>
          <option value="closed">Closed in range</option>
        </select>
      </label>
      <label>
        <span>Sort</span>
        <select
          data-testid="history-sort"
          value={options.sort}
          onchange={(event) => views.setOption("sort", picked(event) as TimelineOptions["sort"])}
        >
          <option value="start">By start</option>
          <option value="closed">By close</option>
          <option value="id">By ID</option>
        </select>
      </label>
      <label>
        <span>Group</span>
        <select
          data-testid="history-group"
          value={options.group}
          onchange={(event) => views.setOption("group", picked(event) as TimelineOptions["group"])}
        >
          <option value="none">No grouping</option>
          <option value="theme">By theme</option>
          <option value="parent">By parent</option>
        </select>
      </label>
      <label title="Project when the todo + doing queue clears, from recent throughput">
        <span>Forecast</span>
        <input
          type="checkbox"
          data-testid="history-forecast-toggle"
          checked={options.forecast}
          onchange={(event) => views.setOption("forecast", event.currentTarget.checked)}
        />
      </label>
      <ul class="legend" aria-label="Legend" data-testid="history-legend">
        {#each STATUS_ORDER as status (status)}
          <li><span class="swatch" style:background={statusColor(status)}></span>{label(status)}</li>
        {/each}
        <li><span class="swatch unknown"></span>Unknown</li>
        <li><span class="diamond" style:background={statusColor("done")}></span>Closed</li>
      </ul>
    </Popover.Content>
  </Popover.Root>
</span>

<style>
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
    max-width: 12rem;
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
  .statuspick :global(.status-trigger.active),
  .display :global(.display-trigger.active) {
    border-color: var(--tk-accent);
  }
  .status-trigger-text {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global(.status-menu),
  :global(.display-menu) {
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
  :global(.display-menu) {
    gap: var(--tk-space-2);
    padding: var(--tk-space-3);
    width: 16rem;
  }
  :global(.display-menu) label {
    align-items: center;
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
    justify-content: space-between;
  }
  :global(.display-menu) select {
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    padding: var(--tk-space-1) var(--tk-select-pad-end) var(--tk-space-1) var(--tk-space-2);
    width: 10rem;
  }
  :global(.display-menu) select.active {
    border-color: var(--tk-accent);
  }
  .legend {
    border-top: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    display: grid;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-1) var(--tk-space-3);
    grid-template-columns: 1fr 1fr;
    list-style: none;
    margin: 0;
    padding: var(--tk-space-3) 0 0;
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
  .swatch.unknown {
    background: repeating-linear-gradient(135deg, var(--tk-border) 0 3px, transparent 3px 7px);
    box-shadow: inset 0 0 0 1px var(--tk-border);
  }
  .diamond {
    display: inline-block;
    height: 9px;
    margin: 0 5px;
    transform: rotate(45deg);
    width: 9px;
  }
</style>
