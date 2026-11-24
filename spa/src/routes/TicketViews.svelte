<script lang="ts">
  // The ticket views' host (TCK-jg75): Board, List, Timeline and Plan, one
  // filter row above them. It stays mounted while the view changes (the
  // shell keys it on the project), so the row keeps its focus and text,
  // and Board ↔ List — one component — refetches nothing. The state and
  // its rules live in lib/ticketViews.svelte.ts.
  import { untrack } from "svelte";
  import { themesList } from "../api/registry.ts";
  import type { ThemeRow } from "../api/types.ts";
  import FilterBar from "../components/FilterBar.svelte";
  import TimelineOptions from "../components/TimelineOptions.svelte";
  import type { ProjectFeed } from "../events/feed.svelte.ts";
  import type { GroupMode } from "../lib/boardModel.ts";
  import type { TicketView } from "../lib/lastView.ts";
  import { views } from "../lib/ticketViews.svelte.ts";
  import { projectKey, useQuery } from "../state/queries.svelte.ts";
  import Board from "./Board.svelte";
  import History from "./History.svelte";
  import Plan from "./Plan.svelte";

  let { code, view, feed }: { code: string; view: TicketView; feed: ProjectFeed } = $props();
  // Captured ONCE: the shell remounts the host per project.
  const projectCode = untrack(() => code);
  // The router announces every later change (ticketViews' onRoute); this
  // is the page's first view.
  untrack(() => views.enter(projectCode, view));

  const themes = useQuery<ThemeRow[]>(projectKey(projectCode, "/api/themes"), themesList);
  $effect(() => {
    themes.mounted = true;
    return () => {
      themes.mounted = false;
    };
  });
</script>

{#snippet options()}
  {#if view === "timeline"}
    <TimelineOptions />
  {:else}
    <!-- TCK-0059: the in-column grouping lens (theme-only since TCK-0080).
         A view lens: URL-synced, never fetched. Per-session (no
         localStorage): absence IS the default. -->
    <select
      data-testid="group-select"
      aria-label="Group"
      value={views.group}
      onchange={(event) => views.setGroup(event.currentTarget.value as GroupMode)}
    >
      <option value="none">No grouping</option>
      <option value="theme">Group by theme</option>
    </select>
  {/if}
{/snippet}

<div class="views" class:fill={view !== "plan"} data-testid="ticket-views" data-view={view}>
  <h1 class="sr">{code} {view}</h1>
  <FilterBar
    themes={Array.isArray(themes.data) ? themes.data : []}
    options={view === "plan" ? undefined : options}
  />
  {#if view === "board" || view === "list"}
    <Board {code} {view} {feed} />
  {:else if view === "timeline"}
    <History {code} {feed} />
  {:else}
    <Plan {code} {feed} />
  {/if}
</div>

<style>
  .views {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
  }
  /* B2 (TCK-0035): the workspace fills the viewport under the shell chrome
     (5rem: top bar and page padding) so drags and scans do not dead-end
     in empty page. dvh (TCK-0078 F6): mobile toolbars make vh lie. At
     phone width the fixed height is dropped (the wrapping filter row
     breaks the arithmetic) and the page scrolls naturally. */
  .views.fill {
    height: calc(100vh - 5rem);
    height: calc(100dvh - 5rem);
  }
  .views.fill > :global(section) {
    flex: 1;
    min-height: 0;
  }
  @media (max-width: 48rem) {
    .views.fill {
      height: auto;
    }
  }
  /* The list's split view: the row yields the peek's width with the list
     (Board.svelte), so its options stay in reach. */
  @media (min-width: 64rem) {
    .views:has(> :global(.board.split)) > :global(.filters) {
      padding-right: calc(min(44rem, 92vw) - var(--tk-space-4));
    }
  }
  .sr {
    clip: rect(0 0 0 0);
    height: 1px;
    margin: 0;
    overflow: hidden;
    position: absolute;
    white-space: nowrap;
    width: 1px;
  }
</style>
