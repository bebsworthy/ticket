<script lang="ts">
  // Board route (/:code) — the interactive kanban (TCK-0024): four open
  // columns + a collapsed-by-default Closed group, pointer DnD with
  // optimistic PATCH + rollback, a kebab menu as the keyboard/AT move
  // path, URL-synced filters, and SSE-driven freshness (the feed's
  // invalidation map refetches these queries; badges ride per-card
  // queries under /api/badges/<id>).
  //
  // Data: TWO list fetches — `status=open` and `status=closed` (the group
  // words). The GET default scope is open-only and repeated `status`
  // params intersect, so one request cannot cover all six columns.
  import { untrack } from "svelte";
  import { taskUpdate, tasksList } from "../api/tasks.ts";
  import { themesList } from "../api/registry.ts";
  import { invalidate, useQuery, projectKey, type QueryEntry } from "../state/queries.svelte.ts";
  import { ConflictError } from "../api/envelope.ts";
  import type { TaskListData, ThemeRow, Ticket } from "../api/types.ts";
  import {
    boardFiltersSearch,
    boardListKey,
    boardListQuery,
    parseBoardFilters,
    type BoardFilters,
  } from "../lib/boardFilters.ts";
  import {
    applyMoveResponse,
    buildBoard,
    claimMove,
    effectiveStatus,
    isCurrentMove,
    type Column,
    type DragGrab,
    type MoveSeqs,
    type StatusOverrides,
  } from "../lib/boardModel.ts";
  import TicketCard from "../components/TicketCard.svelte";
  import ConflictCommands from "../components/ConflictCommands.svelte";

  let { code }: { code: string } = $props();

  // Captured ONCE: the shell remounts the board per navigation
  // (`{#key route}`), so a same-instance code change is not a supported
  // transition — same pattern as Detail.svelte's id capture.
  const projectCode = untrack(() => code);

  // --- filters (URL-synced) ---------------------------------------------------------

  const filters = $state(parseBoardFilters(location.search));

  function syncUrl(): void {
    const search = boardFiltersSearch(filters);
    history.replaceState(null, "", search ? `/${projectCode}?${search}` : `/${projectCode}`);
  }

  function setFilter<K extends keyof BoardFilters>(key: K, value: BoardFilters[K]): void {
    filters[key] = value;
    syncUrl();
  }

  let hasActiveFilters = $derived(
    filters.theme !== null || filters.release !== null || filters.q.length > 0,
  );

  function clearFilters(): void {
    filters.theme = null;
    filters.release = null;
    filters.q = "";
    syncUrl();
  }

  // --- queries ------------------------------------------------------------------------

  const themes = useQuery<ThemeRow[]>(projectKey(projectCode, "/api/themes"), themesList);

  // The two group lists swap entries when the filter key changes (the
  // effect re-runs on filters); entries mount/unmount so SSE invalidation
  // refetches exactly the live ones. untrack: the setup must not depend
  // on the entries' own loading/data churn. Keys carry the project code
  // (GATE-3 hardening): a warm switch mounts fresh, project-scoped
  // entries instead of the prior project's cached rows.
  let openQuery = $state<QueryEntry<TaskListData> | null>(null);
  let closedQuery = $state<QueryEntry<TaskListData> | null>(null);

  $effect(() => {
    const openParams = boardListQuery(filters, "open");
    const closedParams = boardListQuery(filters, "closed");
    let cleanup = (): void => {};
    untrack(() => {
      const nextOpen = useQuery<TaskListData>(
        projectKey(projectCode, boardListKey(filters, "open")),
        () => tasksList(openParams),
      );
      const nextClosed = useQuery<TaskListData>(
        projectKey(projectCode, boardListKey(filters, "closed")),
        () => tasksList(closedParams),
      );
      openQuery = nextOpen;
      closedQuery = nextClosed;
      nextOpen.mounted = true;
      nextClosed.mounted = true;
      cleanup = () => {
        nextOpen.mounted = false;
        nextClosed.mounted = false;
      };
    });
    return () => cleanup();
  });

  $effect(() => {
    themes.mounted = true;
    return () => {
      themes.mounted = false;
    };
  });

  let openRows = $derived(openQuery?.data?.rows ?? []);
  let closedRows = $derived(closedQuery?.data?.rows ?? []);
  // Slug -> registry row: cards render the theme's display name + color
  // (rename-safe identity — the slug stays the ticket's stored value), so
  // a theme rename reflects on chips as soon as SSE refetches /api/themes.
  let themeRows = $derived.by(() => {
    const map = new Map<string, ThemeRow>();
    for (const row of themes.data ?? []) map.set(row.slug, row);
    return map;
  });
  let releases = $derived.by(() => {
    const seen = new Set<number>();
    for (const row of [...openRows, ...closedRows]) {
      if (row.release !== null) seen.add(row.release);
    }
    return [...seen].sort((a, b) => b - a);
  });

  // Truncation hints (the list window is 50/group): when a group's
  // response reports a cut, say so — the columns only ever see the window.
  let openTruncation = $derived.by(() => {
    const data = openQuery?.data;
    return data?.truncated ? { shown: data.shown, total: data.total } : null;
  });
  let closedTruncation = $derived.by(() => {
    const data = closedQuery?.data;
    return data?.truncated ? { shown: data.shown, total: data.total } : null;
  });

  // --- optimistic moves ----------------------------------------------------------------

  let overrides = $state<StatusOverrides>({});
  // Per-card move sequences — the out-of-order PATCH guard: every dispatch
  // claims one, and a response only touches state while it is still the
  // card's newest move (a reordered stale response is dropped).
  let moveSeqs: MoveSeqs = {};
  let model = $derived(buildBoard(openRows, closedRows, overrides, filters.q));
  let boardEmpty = $derived(
    model.open.every((column) => column.tickets.length === 0) &&
      model.other === null &&
      model.closedCount === 0,
  );

  let conflict = $state<{ commands: string[]; reason: string } | null>(null);
  let toasts = $state<{ id: number; text: string }[]>([]);
  let toastSeq = 0;

  function toast(text: string): void {
    const id = ++toastSeq;
    toasts = [...toasts, { id, text }];
    setTimeout(() => {
      toasts = toasts.filter((entry) => entry.id !== id);
    }, 5000);
  }

  /**
   * Success response for move `seq`: merge the PATCH's authoritative
   * ticket into the two group lists (guarded against reordering), or — if
   * the lists are mid-refetch — hand the card back to the fetch cycle.
   */
  function mergeIntoQueries(ticket: Ticket, seq: number): void {
    const open = openQuery;
    const closed = closedQuery;
    if (!(open?.data && closed?.data)) {
      if (isCurrentMove(moveSeqs, ticket.id, seq)) {
        delete overrides[ticket.id];
        invalidate("/api/tasks");
      }
      return;
    }
    const applied = applyMoveResponse(
      open.data.rows,
      closed.data.rows,
      overrides,
      moveSeqs,
      seq,
      ticket,
    );
    if (!applied) return; // stale: a newer move owns the card — drop it
    open.data = { ...open.data, rows: applied.open };
    closed.data = { ...closed.data, rows: applied.closed };
    overrides = applied.overrides; // releases this move's override
  }

  async function moveTicket(id: string, to: string): Promise<void> {
    const row = [...openRows, ...closedRows].find((entry) => entry.id === id);
    if (!row || effectiveStatus(row, overrides) === to) return;
    const seq = claimMove(moveSeqs, id); // this move's guard token
    overrides[id] = to; // optimistic: the card jumps columns immediately
    conflict = null;
    try {
      // The raw merge-patch body IS the CLI patch; the server owns
      // closed_at (SPEC §4.1) — the client sends status only.
      const result = await taskUpdate(id, JSON.stringify({ status: to }));
      mergeIntoQueries(result.ticket, seq);
    } catch (error) {
      if (!isCurrentMove(moveSeqs, id, seq)) return; // superseded: the newer move owns the rollback
      delete overrides[id]; // revert: the card snaps back
      if (error instanceof ConflictError) {
        // 409 ok:true — the move COMMITTED with drift remaining: keep the
        // server's truth (refetch) and surface the byte-pinned commands.
        const first = error.conflicts[0];
        conflict = {
          commands: error.commands,
          reason: first
            ? `${first.path} — ${first.reason}`
            : (error.data.warnings ?? []).join("; "),
        };
        invalidate("/api/tasks");
      } else {
        toast((error as Error).message);
      }
    }
  }

  async function copyId(ticket: Ticket): Promise<void> {
    try {
      await navigator.clipboard.writeText(ticket.id);
      toast(`copied ${ticket.id}`);
    } catch {
      toast(ticket.id); // clipboard unavailable — show the id to copy by eye
    }
  }

  // --- closed group (collapsed by default, localStorage per project) -------------------

  const closedKey = `ticket.spa.board.${projectCode}.closedExpanded`;

  function readClosedExpanded(): boolean {
    try {
      return localStorage.getItem(closedKey) === "1";
    } catch {
      return false;
    }
  }

  let closedExpanded = $state(readClosedExpanded());

  function toggleClosed(): void {
    closedExpanded = !closedExpanded;
    try {
      localStorage.setItem(closedKey, closedExpanded ? "1" : "0");
    } catch {
      // storage unavailable (private mode) — the toggle still works in-memory
    }
  }

  // --- pointer DnD ---------------------------------------------------------------------
  // The ghost IS the card element (position:fixed, pointer-events:none),
  // so elementFromPoint during a drag hit-tests the COLUMN underneath.
  // Drop targets: column sections (header + body) of the six canonical
  // columns — the collapsed Closed group is not one (expand it first).

  interface DragState {
    id: string;
    from: string;
    over: string | null;
    el: HTMLElement;
    grab: DragGrab;
  }

  let drag = $state<DragState | null>(null);

  function onDragKey(event: KeyboardEvent): void {
    if (event.key === "Escape") onDragEnd(true);
  }

  function onDragStart(ticket: Ticket, element: HTMLElement, grab: DragGrab): void {
    drag = { id: ticket.id, from: ticket.status, over: null, el: element, grab };
    element.classList.add("drag-ghost");
    element.style.width = `${grab.width}px`;
    positionGhost(grab.x, grab.y);
    window.addEventListener("keydown", onDragKey);
  }

  function positionGhost(x: number, y: number): void {
    if (!drag) return;
    drag.el.style.left = `${x - drag.grab.offX}px`;
    drag.el.style.top = `${y - drag.grab.offY}px`;
  }

  function onDragMove(x: number, y: number): void {
    if (!drag) return;
    positionGhost(x, y);
    const hit = document.elementFromPoint(x, y)?.closest("[data-drop]") ?? null;
    drag.over = hit?.getAttribute("data-drop") ?? null;
  }

  function onDragEnd(cancelled: boolean): void {
    const current = drag;
    if (!current) return;
    window.removeEventListener("keydown", onDragKey);
    current.el.classList.remove("drag-ghost");
    current.el.style.cssText = "";
    drag = null;
    if (!cancelled && current.over && current.over !== current.from) {
      void moveTicket(current.id, current.over);
    }
  }
</script>

<section class="board" data-testid="board">
  <h1>{code} board</h1>

  {#if openQuery?.error && !openQuery?.data}
    <p class="error" data-testid="board-error">{(openQuery.error as Error).message}</p>
  {:else}
    {#snippet columnView(col: Column, droppable: boolean)}
      <section
        class="column"
        data-testid="board-column"
        data-status={col.status}
        data-drop={droppable ? col.status : undefined}
        class:drop-target={drag?.over === col.status}
      >
        <h2>{col.status} <span class="count">{col.tickets.length}</span></h2>
        <div class="body">
          {#each col.tickets as ticket (ticket.id)}
            <TicketCard
              {ticket}
              code={projectCode}
              themeName={ticket.theme ? (themeRows.get(ticket.theme)?.name ?? null) : null}
              themeColor={ticket.theme ? (themeRows.get(ticket.theme)?.color ?? null) : null}
              onDragStart={onDragStart}
              onDragMove={onDragMove}
              onDragEnd={onDragEnd}
              onMove={(status) => void moveTicket(ticket.id, status)}
              onCopyId={(ticket) => void copyId(ticket)}
            />
          {/each}
        </div>
      </section>
    {/snippet}

    <div class="filters" data-testid="board-filters">
      <label>
        theme
        <select
          data-testid="filter-theme"
          value={filters.theme ?? ""}
          onchange={(event) => setFilter("theme", event.currentTarget.value || null)}
        >
          <option value="">all</option>
          {#each themes.data ?? [] as theme (theme.slug)}
            <option value={theme.slug}>{theme.slug}</option>
          {/each}
        </select>
      </label>
      <label>
        release
        <select
          data-testid="filter-release"
          value={filters.release === null ? "" : String(filters.release)}
          onchange={(event) =>
            setFilter(
              "release",
              event.currentTarget.value === "" ? null : Number(event.currentTarget.value),
            )}
        >
          <option value="">all</option>
          {#each releases as release (release)}
            <option value={String(release)}>{release}</option>
          {/each}
        </select>
      </label>
      <label>
        find
        <input
          data-testid="filter-text"
          type="search"
          placeholder="filter titles — 3+ chars goes server-side"
          value={filters.q}
          oninput={(event) => setFilter("q", event.currentTarget.value)}
        />
      </label>
      {#if hasActiveFilters}
        <button type="button" data-testid="filter-clear" onclick={clearFilters}>clear</button>
      {/if}
    </div>

    {#if !openQuery?.data && !closedQuery?.data}
      <p data-testid="board-loading">loading…</p>
    {:else if boardEmpty}
      <p data-testid="board-empty">no tickets match</p>
    {:else}
      <div class="columns">
        {#each model.open as col (col.status)}
          {@render columnView(col, true)}
        {/each}
        {#if model.other}
          {@render columnView(model.other, false)}
        {/if}
      </div>
      {#if openTruncation}
        <p class="truncated" data-testid="open-truncation">
          showing {openTruncation.shown} of {openTruncation.total} — narrow the filters
        </p>
      {/if}
    {/if}

    <section class="closed" data-testid="closed-group">
      <button
        type="button"
        class="closed-toggle"
        data-testid="closed-toggle"
        aria-expanded={closedExpanded}
        onclick={toggleClosed}
      >
        closed ({model.closedCount}) {closedExpanded ? "▾" : "▸"}
      </button>
      {#if closedExpanded}
        <div class="columns">
          {#each model.closed as col (col.status)}
            {@render columnView(col, true)}
          {/each}
        </div>
      {/if}
      {#if closedTruncation}
        <p class="truncated" data-testid="closed-truncation">
          showing {closedTruncation.shown} of {closedTruncation.total} — narrow the filters
        </p>
      {/if}
    </section>

    {#if conflict}
      <div class="conflict" data-testid="board-conflict">
        <p class="note">move committed — sync conflicts remain:</p>
        <ConflictCommands commands={conflict.commands} reason={conflict.reason} />
      </div>
    {/if}
  {/if}

  <div class="toasts" aria-live="polite">
    {#each toasts as entry (entry.id)}
      <p class="toast" data-testid="board-toast">{entry.text}</p>
    {/each}
  </div>
</section>

<style>
  h1 {
    font-size: var(--tk-font-size-lg);
    margin: 0 0 var(--tk-space-4);
  }
  h2 {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 var(--tk-space-2);
    text-transform: lowercase;
  }
  .filters {
    align-items: end;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-3);
    margin-bottom: var(--tk-space-4);
  }
  .filters label {
    color: var(--tk-text-muted);
    display: flex;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
  }
  .filters select,
  .filters input {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  .filters button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  .columns {
    align-items: start;
    display: grid;
    gap: var(--tk-space-4);
    grid-auto-columns: minmax(230px, 1fr);
    grid-auto-flow: column;
    overflow-x: auto;
    padding-bottom: var(--tk-space-3);
  }
  .column {
    background: color-mix(in srgb, var(--tk-surface) 65%, transparent);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    min-width: 0;
    padding: var(--tk-space-3);
  }
  .column.drop-target {
    border-color: var(--tk-accent);
    box-shadow: 0 0 0 1px var(--tk-accent) inset;
  }
  .column .body {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    min-height: var(--tk-space-5);
  }
  .count {
    color: var(--tk-text-muted);
  }
  .truncated {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-2) 0 0;
  }
  .closed {
    border-top: 1px dashed var(--tk-border);
    margin-top: var(--tk-space-4);
    padding-top: var(--tk-space-3);
  }
  .closed-toggle {
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0;
    text-transform: lowercase;
  }
  .closed-toggle:hover {
    color: var(--tk-text);
  }
  .closed .columns {
    margin-top: var(--tk-space-3);
  }
  /* The drag ghost is the CARD element restyled by Board (the class is
     added from JS to another component's element — hence :global). */
  :global(.drag-ghost) {
    box-shadow: 0 8px 24px rgb(0 0 0 / 25%);
    opacity: 0.92;
    pointer-events: none;
    position: fixed;
    z-index: 100;
  }
  .conflict {
    margin-top: var(--tk-space-4);
  }
  .conflict .note {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 var(--tk-space-2);
  }
  .toasts {
    bottom: var(--tk-space-4);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    position: fixed;
    right: var(--tk-space-4);
    z-index: 200;
  }
  .toast {
    background: var(--tk-text);
    border-radius: var(--tk-radius);
    color: var(--tk-bg);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    max-width: 28rem;
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  .error {
    color: var(--tk-danger);
  }
</style>
