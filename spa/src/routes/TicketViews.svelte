<script lang="ts">
  // The ticket views' host (TCK-jg75): Board, List, Timeline and Streams, one
  // filter row above them. It stays mounted while the view changes (the
  // shell keys it on the project), so the row keeps its focus and text,
  // and Board ↔ List — one component — refetches nothing. The state and
  // its rules live in lib/ticketViews.svelte.ts.
  import { untrack } from "svelte";
  import { changesGet } from "../api/changes.ts";
  import { themesList } from "../api/registry.ts";
  import type { ChangesData, ThemeRow } from "../api/types.ts";
  import ChangesPanel, { CHANGES_PANEL_ID } from "../components/ChangesPanel.svelte";
  import FilterBar from "../components/FilterBar.svelte";
  import TimelineOptions from "../components/TimelineOptions.svelte";
  import type { ProjectFeed } from "../events/feed.svelte.ts";
  import type { GroupMode } from "../lib/boardModel.ts";
  import { shownChanges } from "../lib/changes.ts";
  import { changesPanel } from "../lib/changesPanel.svelte.ts";
  import type { TicketView } from "../lib/lastView.ts";
  import { views } from "../lib/ticketViews.svelte.ts";
  import { projectKey, useQuery } from "../state/queries.svelte.ts";
  import Board from "./Board.svelte";
  import History from "./History.svelte";
  import Streams from "./Streams.svelte";

  let { code, view, feed }: { code: string; view: TicketView; feed: ProjectFeed } = $props();
  // Captured ONCE: the shell remounts the host per project.
  const projectCode = untrack(() => code);
  // The router announces every later change (ticketViews' onRoute); this
  // is the page's first view.
  untrack(() => {
    views.enter(projectCode, view);
    views.watch(projectCode);
  });

  const themes = useQuery<ThemeRow[]>(projectKey(projectCode, "/api/themes"), themesList);
  // TCK-sscm: what others did since the reader's last "Mark as seen".
  const changes = useQuery<ChangesData>(projectKey(projectCode, "/api/changes"), changesGet);
  const changed = $derived(Array.isArray(changes.data?.created) ? changes.data : null);
  const shown = $derived(changed === null ? null : shownChanges(changed, projectCode));
  const changesOpen = $derived(changesPanel.isOpen(projectCode));
  let changesButton = $state<HTMLButtonElement | null>(null);

  $effect(() => {
    themes.mounted = true;
    changes.mounted = true;
    return () => {
      themes.mounted = false;
      changes.mounted = false;
    };
  });

  function seen(): void {
    changesPanel.set(projectCode, false);
    changesButton?.focus();
  }
</script>

{#snippet changesToggle()}
  {#if shown !== null}
    <button
      bind:this={changesButton}
      type="button"
      class="tk-btn tk-btn-secondary tk-btn-sm changes-toggle"
      data-testid="changes-toggle"
      aria-expanded={changesOpen}
      aria-controls={changesOpen ? CHANGES_PANEL_ID : undefined}
      title="What others changed since your last visit"
      onclick={() => changesPanel.set(projectCode, !changesOpen)}
      >Changes{#if shown.count > 0}<span class="changes-count" data-testid="changes-count">{shown.count}</span>{/if}</button
    >
  {/if}
{/snippet}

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

<div class="views" class:fill={view !== "streams"} data-testid="ticket-views" data-view={view}>
  <h1 class="sr">{code} {view}</h1>
  <FilterBar
    themes={Array.isArray(themes.data) ? themes.data : []}
    options={view === "streams" ? undefined : options}
    end={changesToggle}
  />
  {#if changesOpen && changed !== null && shown !== null}
    <ChangesPanel code={projectCode} data={changed} {shown} onseen={seen} />
  {/if}
  {#if view === "board" || view === "list"}
    <Board {code} {view} {feed} />
  {:else if view === "timeline"}
    <History {code} {feed} />
  {:else}
    <Streams {code} {feed} />
  {/if}
</div>

<style>
  .views {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
  }
  /* B2 (TCK-0035): the workspace fills the height the shell gives the page
     (App.svelte) so drags and scans do not dead-end in empty page. */
  .views.fill {
    flex: 1;
    min-height: 0;
  }
  .views.fill > :global(section) {
    flex: 1;
    min-height: 0;
  }
  /* The list's split view: the row yields the peek's width with the list
     (Board.svelte), so its options stay in reach. */
  .views:has(> :global(.board.split)) > :global(.filters) {
    padding-right: calc(min(44rem, 92vw) - var(--tk-space-4));
  }
  .views:has(> :global(.board.split)) > :global(.changes) {
    margin-right: calc(min(44rem, 92vw) - var(--tk-space-4));
  }
  /* As tall as the selects it sits beside. */
  .changes-toggle {
    padding-block: 4px;
  }
  .changes-toggle[aria-expanded="true"] {
    border-color: var(--tk-accent);
  }
  .changes-count {
    background: var(--tk-accent);
    border-radius: 999px;
    color: var(--tk-on-accent);
    min-width: 1em;
    padding: 0 5px;
    text-align: center;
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
