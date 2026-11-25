<script lang="ts">
  // The ticket views' one filter row (TCK-jg75): find · theme · release ·
  // Ready (TCK-p3gf) · the parent chip · count + Clear on the left — shared by every view
  // and kept when switching — and the shown view's own options and the
  // host's `end` on the right. It never remounts between views (the host keeps it), so the
  // row neither flashes nor drops what is being typed.
  //
  // A control narrowing the view wears the accent border (TCK-0098). The
  // `?parent=` filter has no dropdown: it is entered from a parent's "Show
  // children" and shows as a chip (TCK-0116).
  import type { Snippet } from "svelte";
  import type { ThemeRow } from "../api/types.ts";
  import { help } from "../lib/help.svelte.ts";
  import { palette } from "../lib/palette.svelte.ts";
  import { views } from "../lib/ticketViews.svelte.ts";
  import QueryHelp from "./QueryHelp.svelte";

  let { themes, options, end }: { themes: ThemeRow[]; options?: Snippet; end?: Snippet } = $props();

  const filters = $derived(views.shared);
  // TCK-yj16: what is wrong with the query in the field.
  const problem = $derived(views.find.problem);
  // The active value is always an option: a select whose value has none
  // renders blank (a theme that left the registry; the board's releases
  // come from rows the theme filter already narrowed).
  const slugs = $derived.by(() => {
    const all = themes.map((theme) => theme.slug);
    return filters.theme === null || all.includes(filters.theme) ? all : [...all, filters.theme];
  });
  const releases = $derived.by(() => {
    const all = new Set(views.releases);
    if (filters.release !== null) all.add(filters.release);
    return [...all].sort((a, b) => b - a);
  });

  let find = $state<HTMLInputElement | null>(null);

  /** `/` jumps to the find field, from any ticket view. */
  function onKeydown(event: KeyboardEvent): void {
    if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey || event.defaultPrevented) return;
    const el = event.target as Element | null;
    if (el?.closest?.("input, textarea, select, [contenteditable], [data-own-keys]")) return;
    // A modal over the view, or the composer, owns the keyboard.
    if (help.open || palette.open || document.querySelector('[data-testid="ticket-composer"]')) return;
    event.preventDefault();
    find?.focus();
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="filters" role="group" aria-label="Filters" data-testid="view-filters">
  <!-- TCK-0054: human placeholder; the kbd / hint yields as soon as there
       is text. The 3+ chars server-side rule lives in the tooltip. -->
  <span class="findwrap" class:empty={filters.q.length === 0}>
    <input
      bind:this={find}
      data-testid="filter-text"
      type="search"
      aria-label="Find"
      placeholder="Filter titles or IDs…"
      title="Title text, or a ticket number (91, #0091, TCK-009) — 3+ chars goes server-side on the board. Or a query: is:ready assignee:none"
      class:active={filters.q.length > 0}
      aria-invalid={problem !== null}
      aria-describedby={problem !== null ? "filter-problem" : undefined}
      value={filters.q}
      oninput={(event) => views.setShared("q", event.currentTarget.value)}
    />
    {#if filters.q.length === 0}<kbd class="findhint">/</kbd>{/if}
    <QueryHelp />
  </span>
  {#if problem !== null}
    <p class="problem" id="filter-problem" role="status" data-testid="filter-problem" title={problem}>{problem}</p>
  {/if}
  <select
    data-testid="filter-theme"
    aria-label="Theme"
    class:active={filters.theme !== null}
    value={filters.theme ?? ""}
    onchange={(event) => views.setShared("theme", event.currentTarget.value || null)}
  >
    <option value="">All themes</option>
    {#each slugs as slug (slug)}
      <option value={slug}>{slug}</option>
    {/each}
  </select>
  <select
    data-testid="filter-release"
    aria-label="Release"
    class:active={filters.release !== null}
    value={filters.release === null ? "" : String(filters.release)}
    onchange={(event) =>
      views.setShared("release", event.currentTarget.value === "" ? null : Number(event.currentTarget.value))}
  >
    <option value="">All releases</option>
    {#each releases as release (release)}
      <!-- TCK-0054: numeric wire value, R-prefixed display label. -->
      <option value={String(release)}>{`R${release}`}</option>
    {/each}
  </select>
  <button
    type="button"
    class="tk-btn tk-btn-secondary tk-btn-sm ready"
    class:active={filters.ready}
    data-testid="filter-ready"
    aria-pressed={filters.ready}
    title="Only tickets that can start now: nothing open blocks them, no blocking question waits, nobody holds them"
    onclick={() => views.setShared("ready", !filters.ready)}>Ready</button
  >
  {#if filters.parent}
    <span class="parent-filter" data-testid="filter-parent">
      <span title={views.parentTitle ?? filters.parent}>Children of {filters.parent}</span>
      <button
        type="button"
        data-testid="filter-parent-clear"
        aria-label={`Remove the children-of-${filters.parent} filter`}
        title="Remove this filter"
        onclick={() => views.setShared("parent", null)}>×</button
      >
    </span>
  {/if}
  {#if views.count > 0}
    <span class="filter-count" data-testid="filter-count">
      {views.count === 1 ? "1 filter" : `${views.count} filters`}
    </span>
    <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" data-testid="filter-clear" onclick={() => views.clear()}>
      Clear
    </button>
  {/if}
  <div class="end">
    {#if options}
      <div class="options" data-testid="view-options">{@render options()}</div>
    {/if}
    {@render end?.()}
  </div>
</div>

<style>
  .filters,
  .options {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
  }
  .end {
    align-items: flex-start;
    display: flex;
    gap: var(--tk-space-2);
    margin-left: auto;
  }
  /* The options' controls come from other components (the views' own). */
  .filters :global(select),
  .filters input {
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  .filters :global(select) {
    padding-right: var(--tk-select-pad-end);
  }
  .filters :global(.active) {
    border-color: var(--tk-accent);
  }
  /* As tall as the selects it sits beside. */
  .ready {
    align-self: stretch;
  }
  .filter-count {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    white-space: nowrap;
  }
  .findwrap {
    position: relative;
  }
  .findwrap input {
    padding-right: 30px; /* the ?'s lane — text never runs under it */
    width: 13rem;
  }
  .findwrap.empty input {
    padding-right: 56px; /* and the kbd hint's */
  }
  .findwrap input[aria-invalid="true"] {
    border-color: var(--tk-danger);
  }
  /* Last in the row on a wide page: what shows moves down, nothing sideways. */
  .problem {
    color: var(--tk-danger);
    flex: 1 1 100%;
    font-size: var(--tk-font-size-sm);
    margin: 0;
    min-width: 0;
    order: 1;
    overflow-wrap: anywhere;
  }
  /* ShortcutHelp's kbd recipe minus the sheet's min-width/centering. */
  .findhint {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs, 11px);
    line-height: 1;
    padding: 1px var(--tk-space-2);
    pointer-events: none;
    position: absolute;
    right: 30px;
    top: 50%;
    transform: translateY(-50%);
  }
  /* TCK-0116: the active parent filter's removable chip. */
  .parent-filter {
    align-items: center;
    border: 1px solid var(--tk-accent);
    border-radius: 999px;
    color: var(--tk-text);
    display: inline-flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
    padding: 0 0 0 var(--tk-space-2);
    white-space: nowrap;
  }
  .parent-filter button {
    background: none;
    border: none;
    border-radius: 999px;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    height: 24px;
    width: 24px;
  }
  .parent-filter button:hover {
    color: var(--tk-danger);
  }
  /* The toolbar folds on a phone: find on its own, the selects sharing
     the next row, the options and the host's `end` after them. */
  @media (max-width: 48rem) {
    .findwrap,
    .end {
      flex: 1 1 100%;
    }
    .options {
      flex: 1 1 0;
      min-width: 0;
    }
    .findwrap input {
      box-sizing: border-box;
      width: 100%;
    }
    .problem {
      order: 0;
    }
    .filters :global(select) {
      flex: 1 1 0;
      min-width: 0;
    }
  }
</style>
