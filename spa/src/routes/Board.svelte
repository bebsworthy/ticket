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
    LIST_WINDOW,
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
    type GroupMode,
    type MoveSeqs,
    type OrderOverrides,
    type StatusOverrides,
  } from "../lib/boardModel.ts";
  import TicketCard from "../components/TicketCard.svelte";
  import ConflictCommands from "../components/ConflictCommands.svelte";
  import NewTicketComposer from "../components/NewTicketComposer.svelte";
  // G1 (TCK-0033): the shell's "+ New" routes here with a pending request
  // — consume it once on mount so the composer opens even though this
  // component instance is fresh.
  import { consumeNewTicketRequest } from "../lib/newTicket.svelte.ts";
  // TCK-0055: the palette's board-scope commands arrive over this channel.
  import { boardCommands, drainBoardCommands } from "../lib/boardCommands.svelte.ts";
  // TCK-0058: the multi-selection state machine (pure lib, see there).
  import { prune, rangeTo, toggle } from "../lib/boardSelection.ts";
  import { router } from "../lib/router.svelte.ts";
  import { STATUS_ORDER, statusColor } from "../lib/statusColor.ts";

  let { code }: { code: string } = $props();

  // Captured ONCE: the shell remounts the board per navigation
  // (`{#key route}`), so a same-instance code change is not a supported
  // transition — same pattern as Detail.svelte's id capture.
  const projectCode = untrack(() => code);

  // --- filters (URL-synced) ---------------------------------------------------------

  // Column order (TCK-0080) is the tickets' own `card_rank` — server
  // state, not a view preference; there is nothing left to seed.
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
    // The group lens (TCK-0059) gets the courtesy of surviving "clear
    // filters" — it is a view preference, not a filter.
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

  // TCK-0092: each group's list window — the API default (50) until a
  // truncated group's "show more" widens it by another LIST_WINDOW (a
  // wider `limit` = a new cache key; SSE invalidation refetches whichever
  // window is mounted). Per board instance, never persisted. The closed
  // window is the newest closes: the API orders Closed-only scopes by
  // `closed_at` DESC, so widening reaches further back in time.
  const windows = $state({ open: LIST_WINDOW, closed: LIST_WINDOW });
  // The entry a widening swapped OUT, held (with its window-free filter
  // key) so the columns keep rendering it until the wider fetch lands —
  // no empty-column flash. Only consulted while the filters still match.
  type HeldWindow = { base: string; entry: QueryEntry<TaskListData> };
  let held = $state.raw<{ open: HeldWindow | null; closed: HeldWindow | null }>({
    open: null,
    closed: null,
  });

  $effect(() => {
    const openWindow = windows.open;
    const closedWindow = windows.closed;
    const openParams = boardListQuery(filters, "open", openWindow);
    const closedParams = boardListQuery(filters, "closed", closedWindow);
    let cleanup = (): void => {};
    untrack(() => {
      const nextOpen = useQuery<TaskListData>(
        projectKey(projectCode, boardListKey(filters, "open", openWindow)),
        () => tasksList(openParams),
      );
      const nextClosed = useQuery<TaskListData>(
        projectKey(projectCode, boardListKey(filters, "closed", closedWindow)),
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

  /** A group's list data: the mounted window's, else (mid-widening) the
   * held narrower window's while it still answers the same filters. */
  function groupData(
    query: QueryEntry<TaskListData> | null,
    hold: HeldWindow | null,
    group: "open" | "closed",
  ): TaskListData | undefined {
    if (query?.data) return query.data;
    if (hold && hold.base === boardListKey(filters, group)) return hold.entry.data;
    return undefined;
  }
  let openData = $derived(groupData(openQuery, held.open, "open"));
  let closedData = $derived(groupData(closedQuery, held.closed, "closed"));
  let openRows = $derived(openData?.rows ?? []);
  let closedRows = $derived(closedData?.rows ?? []);

  /** "show more" (TCK-0092): widen the group's window by LIST_WINDOW. */
  function showMore(group: "open" | "closed"): void {
    const current = group === "open" ? openQuery : closedQuery;
    // Hold the window being swapped out — unless it is itself still
    // loading (a quick double click), then keep the older hold.
    if (current?.data) {
      held = { ...held, [group]: { base: boardListKey(filters, group), entry: current } };
    }
    windows[group] += LIST_WINDOW;
  }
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

  // Truncation hints (the list window is 50/group until widened): when a
  // group's response reports a cut, say so and offer "show more"
  // (TCK-0092) — the columns only ever see the window. `pending` = a
  // wider window is in flight (the held narrower one is rendering).
  type Truncation = { shown: number; total: number; more: number; pending: boolean };
  function truncationOf(data: TaskListData | undefined, query: QueryEntry<TaskListData> | null): Truncation | null {
    if (!data?.truncated) return null;
    return {
      shown: data.shown,
      total: data.total,
      more: Math.min(LIST_WINDOW, data.total - data.shown),
      // In flight only — a failed wider fetch re-enables the control.
      pending: !query?.data && query?.loading === true,
    };
  }
  let openTruncation = $derived(truncationOf(openData, openQuery));
  let closedTruncation = $derived(truncationOf(closedData, closedQuery));

  // --- optimistic moves ----------------------------------------------------------------

  let overrides = $state<StatusOverrides>({});
  // TCK-0080: pending same-column reorders (id → the id to sit before,
  // null = the tail) — cleared when the PATCH's authoritative rank lands.
  let orderOverrides = $state<OrderOverrides>({});
  // Per-card move sequences — the out-of-order PATCH guard: every dispatch
  // claims one, and a response only touches state while it is still the
  // card's newest move (a reordered stale response is dropped).
  let moveSeqs: MoveSeqs = {};
  // --- grouping lens (TCK-0059): in-column sections ------------------------------------

  // `filters.group` is consumed ONLY by the model derived below (and the
  // template) — never by the query-mount effect above, whose boardListQuery
  // picks its wire fields explicitly. Toggling the lens re-partitions the
  // already-fetched rows; it must never rebuild a fetch.

  // Collapse state: ONE in-memory map keyed by group key (theme slug
  // or "" for the ungrouped tail), so collapsing a group collapses it in
  // EVERY column at once. Deliberately not localStorage — the lens itself
  // is a per-session, URL-only view, so its collapse state dies with the
  // page too.
  let collapsedGroups = $state<Record<string, boolean>>({});

  function toggleGroup(key: string): void {
    collapsedGroups[key] = !collapsedGroups[key];
  }

  let model = $derived(buildBoard(openRows, closedRows, overrides, orderOverrides, filters.q, filters.group));
  let boardEmpty = $derived(
    model.open.every((column) => column.tickets.length === 0) &&
      model.other === null &&
      model.closedCount === 0,
  );

  let conflict = $state<{ commands: string[]; reason: string } | null>(null);
  // G4 (TCK-0034): toasts may carry one UNDO action — a move's counter-move.
  let toasts = $state<
    { id: number; text: string; action?: { label: string; run: () => void } }[]
  >([]);
  let toastSeq = 0;

  function toast(
    text: string,
    action?: { label: string; run: () => void },
  ): void {
    const id = ++toastSeq;
    toasts = [...toasts, { id, text, action }];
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
        delete orderOverrides[ticket.id];
        invalidate("/api/tasks");
      }
      return;
    }
    const applied = applyMoveResponse(
      open.data.rows,
      closed.data.rows,
      overrides,
      orderOverrides,
      moveSeqs,
      seq,
      ticket,
    );
    if (!applied) return; // stale: a newer move owns the card — drop it
    open.data = { ...open.data, rows: applied.open };
    closed.data = { ...closed.data, rows: applied.closed };
    overrides = applied.overrides; // releases this move's override
    orderOverrides = applied.order; // and its pending reorder
  }

  /**
   * The silent PATCH core (TCK-0058) every board mutation shares — claim a
   * move seq, apply the optimistic status override, send the merge-patch,
   * merge the authoritative response (or roll back), and route a 409 to
   * the conflict panel with a refetch. Callers add their own surface:
   * moveTicket wraps it with the per-move toast + Undo, the bulk loop runs
   * it silent. `patch` is the raw merge-patch body (the CLI's stdin shape;
   * null clears optionals — Detail's patchMeta precedent).
   */
  type PatchResult =
    | { kind: "applied"; ticket: Ticket; seq: number }
    | { kind: "stale" } // superseded: a newer move owns the card
    | { kind: "conflict" } // 409 ok:true — committed, panel surfaced
    | { kind: "failed"; error: unknown };

  async function patchTicket(
    id: string,
    patch: Record<string, unknown>,
    orderBefore?: string | null,
  ): Promise<PatchResult> {
    const seq = claimMove(moveSeqs, id); // this move's guard token
    // Only status is a board-visual field (the card jumps columns); the
    // other merge fields ride the authoritative response instead.
    const to = typeof patch.status === "string" ? patch.status : null;
    if (to !== null) overrides[id] = to; // optimistic
    if (patch.position !== undefined) orderOverrides[id] = orderBefore ?? null;
    try {
      // The raw merge-patch body IS the CLI patch; the server owns
      // closed_at (SPEC §4.1) and the card_rank (TCK-0080).
      const result = await taskUpdate(id, JSON.stringify(patch));
      mergeIntoQueries(result.ticket, seq);
      return { kind: "applied", ticket: result.ticket, seq };
    } catch (error) {
      if (!isCurrentMove(moveSeqs, id, seq)) return { kind: "stale" }; // superseded: the newer move owns the rollback
      if (to !== null) delete overrides[id]; // revert: the card snaps back
      if (patch.position !== undefined) delete orderOverrides[id];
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
        return { kind: "conflict" };
      }
      return { kind: "failed", error };
    }
  }

  /**
   * The guarded status move: `to` the column, optionally `before` a card
   * (TCK-0080's positioned drop — omitted/undefined appends, the
   * q-000017 default). The same-column `before`-only reorder goes through
   * reorderTicket below.
   */
  async function moveTicket(id: string, to: string, before?: string): Promise<void> {
    const row = [...openRows, ...closedRows].find((entry) => entry.id === id);
    if (!row || effectiveStatus(row, overrides) === to) return;
    const from = effectiveStatus(row, overrides); // the Undo target (G4)
    conflict = null;
    const patch: Record<string, unknown> =
      before === undefined ? { status: to } : { status: to, position: { before } };
    const result = await patchTicket(id, patch, before ?? null);
    if (result.kind === "applied") {
      // G4 (TCK-0034): every successful move is undoable for its toast
      // lifetime — the counter-move rides the same guarded path.
      if (isCurrentMove(moveSeqs, id, result.seq)) {
        const label = `${result.ticket.id} → ${to}`;
        toast(label, { label: "Undo", run: () => void moveTicket(id, from) });
      }
    } else if (result.kind === "failed") {
      toast((result.error as Error).message);
    }
  }

  /** The same-column drag: take a position without changing status. */
  async function reorderTicket(id: string, before: string | null): Promise<void> {
    const row = [...openRows, ...closedRows].find((entry) => entry.id === id);
    if (!row) return;
    conflict = null;
    const patch: Record<string, unknown> =
      before === null ? { position: "bottom" } : { position: { before } };
    const result = await patchTicket(id, patch, before);
    if (result.kind === "failed") toast((result.error as Error).message);
  }

  // --- bulk actions (TCK-0058) ----------------------------------------------------------
  // The bar's four selects reduce to one loop: walk the selection in
  // RENDER order (orderedIds — the order the cards sit in, groups
  // included), patch each card silently through patchTicket, stop at the
  // first rejection. Every applied card's from-value is captured so one
  // batched Undo can replay the counter-patches in order.

  interface UndoStep {
    id: string;
    field: "status" | "theme" | "release";
    from: unknown;
  }

  let bulkRunning = $state(false);
  let bulkDone = $state(0);
  let bulkTotal = $state(0);

  async function runBulk(
    field: UndoStep["field"],
    value: unknown,
    summary: (n: number) => string,
  ): Promise<void> {
    if (bulkRunning) return;
    const ids = orderedIds.filter((id) => selectedIds.has(id));
    if (ids.length === 0) return;
    bulkRunning = true;
    bulkDone = 0;
    bulkTotal = ids.length;
    conflict = null;
    const undo: UndoStep[] = [];
    let failure: string | null = null;
    for (const id of ids) {
      const row = [...openRows, ...closedRows].find((entry) => entry.id === id);
      const from = row
        ? field === "status"
          ? effectiveStatus(row, overrides)
          : row[field]
        : undefined;
      if (!row || from === value) {
        bulkDone += 1; // nothing to send: still counts against the progress line
        continue;
      }
      const result = await patchTicket(id, { [field]: value });
      if (result.kind === "applied" || result.kind === "conflict") {
        // A 409 counts as updated: the PATCH committed; the panel rides above.
        undo.push({ id, field, from });
      } else if (result.kind === "failed") {
        failure = (result.error as Error).message;
        break; // stop on first rejection — the rest stay selected for a retry
      }
      bulkDone += 1;
    }
    bulkRunning = false;
    if (failure !== null) {
      // Keep the UNPROCESSED cards selected (the updated ones drop out) so
      // the user can retry the tail without re-picking the head.
      const patched = new Set(undo.map((step) => step.id));
      selectedIds = prune(selectedIds, orderedIds.filter((id) => !patched.has(id)));
      toast(`${summary(undo.length)} — stopped: ${failure}`);
      return;
    }
    clearSelection();
    toast(
      summary(undo.length),
      undo.length > 0 ? { label: "Undo", run: () => void replayBulkUndo(undo) } : undefined,
    );
  }

  /** The batched Undo: replay every captured from-value, in capture order,
   * silently — one summary toast, no per-card noise, no nested undo. */
  async function replayBulkUndo(steps: UndoStep[]): Promise<void> {
    let n = 0;
    for (const step of steps) {
      const result = await patchTicket(step.id, { [step.field]: step.from });
      if (result.kind === "applied" || result.kind === "conflict") n += 1;
    }
    toast(`reverted ${n} ticket${n === 1 ? "" : "s"}`);
  }

  function bulkStatus(to: string): void {
    void runBulk("status", to, (n) => `moved ${n} → ${to}`);
  }

  function bulkTheme(to: string | null): void {
    void runBulk("theme", to, (n) =>
      to === null ? `cleared theme on ${n}` : `set theme ${to} on ${n}`);
  }

  function bulkRelease(to: number | null): void {
    void runBulk("release", to, (n) =>
      to === null ? `cleared release on ${n}` : `set release R${to} on ${n}`);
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

  // --- creation (G1, TCK-0033) -----------------------------------------------------------

  let composerOpen = $state(false);

  $effect(() => {
    if (consumeNewTicketRequest()) composerOpen = true;
  });

  // The palette's board commands (TCK-0055) drain through the SAME
  // functions the pointer controls call below — setFilter / clearFilters
  // / toggleClosed — so URL sync and fetch keys behave identically
  // whichever path fired. Reading the queue tracks it (the newTicket
  // pattern above): the drain empties it and the effect settles on the
  // next pass.
  $effect(() => {
    for (const cmd of drainBoardCommands()) {
      switch (cmd.kind) {
        case "set-filter":
          if (cmd.theme !== undefined) setFilter("theme", cmd.theme ?? null);
          if (cmd.release !== undefined) setFilter("release", cmd.release ?? null);
          break;
        case "clear-filters":
          clearFilters();
          break;
        case "toggle-closed":
          toggleClosed();
          break;
      }
    }
  });

  /** The composer landed one: reveal it even if active filters would
   * hide it, then toast. The lists refetch via the tasks-family sweep. */
  function onCreated(id: string): void {
    composerOpen = false;
    if (hasActiveFilters) clearFilters();
    invalidate("/api/tasks");
    toast(`created ${id}`);
  }

  // --- pointer DnD ---------------------------------------------------------------------
  // The ghost IS the card element (position:fixed — applied INLINE in
  // onDragStart, see there — pointer-events:none), so elementFromPoint
  // during a drag hit-tests the COLUMN and the CARDS underneath.
  // Drop targets: column sections (header + body) of the six canonical
  // columns — the collapsed Closed group is not one (expand it first) —
  // plus, since TCK-0080, the cards themselves: the pointer's position
  // within a hovered card's midpoint picks the insertion point (before
  // that card, or before the NEXT one below the midpoint), and a drop on
  // bare column space appends to the end. The drop patches `status`
  // (cross-column), `position` (same-column reorder), or both.

  interface DragState {
    id: string;
    from: string;
    /** The hovered column's status (data-drop), or null. */
    over: string | null;
    /** The insertion point: sit before this card (null = the column
     * tail). Recomputed on every pointer move. */
    before: string | null;
    el: HTMLElement;
    grab: DragGrab;
  }

  let drag = $state<DragState | null>(null);

  function onDragKey(event: KeyboardEvent): void {
    if (event.key === "Escape") onDragEnd(true);
  }

  function onDragStart(ticket: Ticket, element: HTMLElement, grab: DragGrab): void {
    drag = { id: ticket.id, from: ticket.status, over: null, before: null, el: element, grab };
    element.classList.add("drag-ghost");
    // position/width go INLINE, not in the .drag-ghost class: TicketCard's
    // scoped `.card.svelte-x { position: relative; width: 100% }` (0-2-0)
    // beats an unscoped class (0-1-0), and relative + left/top offsets from
    // the card's own slot — the ghost drifts away from the pointer and is
    // clipped by the column scroller (TCK-0039). Inline beats both; width
    // must be pinned because fixed resolves 100% against the viewport.
    element.style.position = "fixed";
    element.style.width = `${grab.width}px`;
    positionGhost(grab.x, grab.y);
    window.addEventListener("keydown", onDragKey);
  }

  function positionGhost(x: number, y: number): void {
    if (!drag) return;
    drag.el.style.left = `${x - drag.grab.offX}px`;
    drag.el.style.top = `${y - drag.grab.offY}px`;
  }

  /** The insertion point within the hovered card: above its vertical
   * midpoint → before it; below → before its NEXT sibling (null when it
   * is the column's last card — the tail). */
  function onDragMove(x: number, y: number): void {
    if (!drag) return;
    positionGhost(x, y);
    const hit = document.elementFromPoint(x, y)?.closest("[data-drop]") ?? null;
    drag.over = hit?.getAttribute("data-drop") ?? null;
    // The card under the pointer decides the slot: above its midpoint we
    // sit before it, below it we sit before the next card (the tail when
    // there is none).
    drag.before = null;
    if (!drag.over) return;
    let node = document.elementFromPoint(x, y)?.closest('[data-testid="ticket-card"]') ?? null;
    while (node) {
      const id = node.getAttribute("data-id") ?? "";
      if (id !== drag.id) {
        const rect = node.getBoundingClientRect();
        drag.before = y <= rect.top + rect.height / 2 ? id : nextCardId(node, drag.id);
        return;
      }
      // The dragged card's own slot (pointer-events:none makes this rare)
      // — walk outward to its siblings.
      node = node.parentElement?.closest('[data-testid="ticket-card"]') ?? null;
    }
  }

  /** The id of the first card AFTER `skipId` following `node` in its
   * column (the drop sits before it); null = the tail. */
  function nextCardId(node: Element, skipId: string): string | null {
    let cursor: Element | null = node;
    while ((cursor = cursor.nextElementSibling)) {
      const id = cursor.getAttribute("data-id");
      if (id && id !== skipId) return id;
    }
    return null;
  }

  function onDragEnd(cancelled: boolean): void {
    const current = drag;
    if (!current) return;
    window.removeEventListener("keydown", onDragKey);
    current.el.classList.remove("drag-ghost");
    current.el.style.cssText = "";
    drag = null;
    if (cancelled || !current.over) return;
    if (current.over === current.from) {
      // Same column: a reorder (the rank write is idempotent — sending an
      // unchanged position is a harmless no-op write the server skips).
      void reorderTicket(current.id, current.before);
    } else if (current.before === null) {
      void moveTicket(current.id, current.over); // append (q-000017)
    } else {
      void moveTicket(current.id, current.over, current.before);
    }
  }

  // --- keyboard triage layer (G2, TCK-0034) --------------------------------------------
  // One selection cursor over the visible cards: j/k walk it (shift held:
  // TCK-0058 extends the bulk set along the walk), 1..6 move the selected
  // ticket — or the WHOLE bulk set — through the canonical six (same
  // guarded PATCH path as the menu/drag), x toggles the cursor card in
  // the bulk set, Enter opens detail, Escape clears the set then the
  // cursor. `/` is the find shortcut even when the selection is empty.
  // Typing targets always win — the board never steals keystrokes from
  // the composer, menus, or filters.

  let selectedId = $state<string | null>(null);

  // TCK-0058: the multi-selection SET — independent of the j/k cursor
  // (`selectedId` above stays the single cursor and its behavior). x
  // toggles the cursor card, shift-j/k union the walked range, modifier
  // clicks toggle or slice, and the digits act on the whole set.
  // `anchorId` is the fixed end of the current shift-run (keyboard or
  // pointer): a range select = everything from the anchor to the moving
  // end, in render order. A plain j/k ends the run (anchor re-seats on
  // the new cursor); Escape clears the set and the anchor together.
  let selectedIds = $state<Set<string>>(new Set());
  let anchorId = $state<string | null>(null);

  function clearSelection(): void {
    selectedIds = new Set();
    anchorId = null;
  }

  /** TCK-0058: modifier-click selection handed up by TicketCard — shift =
   * range from the anchor (the shift-run semantics, pointer flavor),
   * ctrl/⌘ = toggle. Plain clicks never land here: the card opens. */
  function onCardSelect(ticket: Ticket, event: MouseEvent): void {
    if (event.shiftKey) {
      const range = rangeTo(orderedIds, anchorId ?? selectedId, ticket.id);
      const merged = new Set(selectedIds);
      for (const id of range) merged.add(id);
      selectedIds = merged;
      if (anchorId === null || !orderedIds.includes(anchorId)) anchorId = ticket.id;
    } else {
      selectedIds = toggle(selectedIds, ticket.id);
    }
  }

  let orderedIds = $derived.by(() => {
    // The cursor universe is what the column BODIES render: grouped
    // columns walk their sections' cards (collapsed sections are out of
    // reach — the prune effect below then clears a buried cursor);
    // ungrouped columns walk the flat list as always.
    const ids: string[] = [];
    const walk = (col: Column): void => {
      if (col.groups) {
        for (const group of col.groups) {
          if (collapsedGroups[group.key]) continue;
          for (const ticket of group.tickets) ids.push(ticket.id);
        }
      } else {
        for (const ticket of col.tickets) ids.push(ticket.id);
      }
    };
    for (const col of model.open) walk(col);
    if (model.other) walk(model.other);
    return ids;
  });

  // A selection that filters/columns no longer render goes quiet instead
  // of pointing at a stale card. TCK-0058: the bulk set prunes on the
  // SAME events (filter changes AND group collapses — both re-walk
  // orderedIds), and the shift-anchor with it, so a buried card can never
  // resurrect into the next range. The cursor value also MIRRORS to the
  // board command channel (TCK-0055) — the palette will label its
  // selection-targeted commands (v1.5) from there — and the mirror
  // clears on unmount so a dead board can never leave an id behind.
  $effect(() => {
    if (selectedId !== null && !orderedIds.includes(selectedId)) selectedId = null;
    if (selectedIds.size > 0) {
      const kept = prune(selectedIds, orderedIds);
      if (kept.size !== selectedIds.size) selectedIds = kept;
    }
    if (anchorId !== null && !orderedIds.includes(anchorId)) anchorId = null;
    boardCommands.selectedId = selectedId;
    return () => {
      boardCommands.selectedId = null;
    };
  });

  $effect(() => {
    if (!selectedId) return;
    document
      .querySelector(`[data-testid="ticket-card"][data-id="${CSS.escape(selectedId)}"]`)
      ?.scrollIntoView({ block: "nearest" });
  });

  function typingInto(event: KeyboardEvent): boolean {
    const el = event.target as Element | null;
    return !!el?.closest("input, textarea, select, [contenteditable]");
  }

  /** Move the cursor one card down/up. `extend` (TCK-0058, shift-j/k)
   * unions everything crossed into the bulk set: the anchor pins the
   * run's start (the cursor where shift was first held), a plain move
   * ends any run by re-seating the anchor on the new cursor. */
  function moveSelection(delta: 1 | -1, extend = false): void {
    if (orderedIds.length === 0) return;
    const index = selectedId === null ? -1 : orderedIds.indexOf(selectedId);
    let next: string;
    if (index === -1) {
      next = delta === 1 ? orderedIds[0] : orderedIds[orderedIds.length - 1];
    } else {
      const target = index + delta;
      next =
        target < 0
          ? orderedIds[0]
          : target >= orderedIds.length
            ? orderedIds[orderedIds.length - 1]
            : orderedIds[target];
    }
    selectedId = next;
    if (extend) {
      if (anchorId === null) anchorId = index === -1 ? next : orderedIds[index];
      const range = rangeTo(orderedIds, anchorId, next);
      const merged = new Set(selectedIds);
      for (const id of range) merged.add(id);
      selectedIds = merged;
    } else {
      anchorId = next;
    }
  }

  function onBoardKeydown(event: KeyboardEvent): void {
    if (composerOpen || typingInto(event) || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === "/") {
      // Only when the find field actually exists on this view.
      const find = document.querySelector<HTMLInputElement>('[data-testid="filter-text"]');
      if (!find) return;
      event.preventDefault();
      find.focus();
      return;
    }
    if (event.key === "j" || event.key === "J") {
      event.preventDefault();
      moveSelection(1, event.shiftKey);
    } else if (event.key === "k" || event.key === "K") {
      event.preventDefault();
      moveSelection(-1, event.shiftKey);
    } else if (event.key === "x") {
      // TCK-0058: toggle the cursor card in the bulk set. Adding advances
      // the cursor (the triage muscle — x x x sweeps down the column);
      // removing keeps it put.
      if (selectedId === null || drag) return;
      event.preventDefault();
      const next = toggle(selectedIds, selectedId);
      const added = next.size > selectedIds.size;
      selectedIds = next;
      if (added) moveSelection(1);
    } else if (event.key === "Enter" && selectedId !== null && !drag) {
      event.preventDefault();
      router.go(`/${projectCode}/t/${encodeURIComponent(selectedId)}`);
    } else if (/^[1-6]$/.test(event.key)) {
      if (drag) return;
      // TCK-0058: with a bulk set active the digit moves EVERY selected
      // card; without one it stays the single-ticket move.
      if (selectedIds.size > 0) {
        event.preventDefault();
        const to = STATUS_ORDER[Number(event.key) - 1];
        bulkStatus(to);
      } else if (selectedId !== null) {
        event.preventDefault();
        void moveTicket(selectedId, STATUS_ORDER[Number(event.key) - 1]);
      }
    } else if (event.key === "Escape") {
      // TCK-0058: two-stage clear — the bulk set first, then the cursor.
      if (selectedIds.size > 0) clearSelection();
      else if (selectedId !== null) selectedId = null;
    }
  }
</script>

<svelte:window onkeydown={onBoardKeydown} />

<section class="board" data-testid="board">
  <h1>{code} board</h1>

  {#if openQuery?.error && !openData}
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
        <h2>
          <!-- B1 (TCK-0035): the column header wears its status token, so
               the color system is visible even before reading. -->
          <span class="hdot" style={`background:${statusColor(col.status)}`} aria-hidden="true"></span>
          {col.status} <span class="count">{col.tickets.length}</span>
        </h2>
        <div class="body">
          {#snippet card(ticket: Ticket)}
            <TicketCard
              {ticket}
              code={projectCode}
              themeName={ticket.theme ? (themeRows.get(ticket.theme)?.name ?? null) : null}
              themeColor={ticket.theme ? (themeRows.get(ticket.theme)?.color ?? null) : null}
              selected={selectedId === ticket.id}
              picked={selectedIds.has(ticket.id)}
              onDragStart={onDragStart}
              onDragMove={onDragMove}
              onDragEnd={onDragEnd}
              onMove={(status) => void moveTicket(ticket.id, status)}
              onCopyId={(ticket) => void copyId(ticket)}
              onCardSelect={onCardSelect}
            />
          {/snippet}
          {#if col.groups}
            <!-- TCK-0059: grouped body — sections under small headers
                 (non-empty only; the model never emits empty groups).
                 Headers carry NO data-drop: the hit target for a drag is
                 still the status-keyed column around them. -->
            {#each col.groups as group (group.key)}
              <section class="group" data-group={group.key}>
                <button
                  type="button"
                  class="group-head"
                  data-testid="group-head"
                  aria-expanded={!collapsedGroups[group.key]}
                  onclick={() => toggleGroup(group.key)}
                >
                  {#if group.key === ""}
                    <span class="gname">no theme</span>
                  {:else}
                    <span
                      class="hdot"
                      style={`background:${themeRows.get(group.key)?.color ?? "var(--tk-border)"}`}
                      aria-hidden="true"
                    ></span>
                    <span class="gname">{themeRows.get(group.key)?.name ?? group.key}</span>
                  {/if}
                  <span class="count">{group.tickets.length}</span>
                  <span class="chev" aria-hidden="true">{collapsedGroups[group.key] ? "▸" : "▾"}</span>
                </button>
                {#if !collapsedGroups[group.key]}
                  {#each group.tickets as ticket (ticket.id)}
                    {@render card(ticket)}
                  {/each}
                {/if}
              </section>
            {/each}
          {:else}
            {#each col.tickets as ticket (ticket.id)}
              {@render card(ticket)}
            {/each}
          {/if}
        </div>
      </section>
    {/snippet}

    {#snippet truncationView(group: "open" | "closed", cut: Truncation, offerMore: boolean = true)}
      <p class="truncated" data-testid={`${group}-truncation`}>
        showing {cut.shown} of {cut.total}
        {#if offerMore}
          — <button
            type="button"
            class="show-more"
            data-testid={`${group}-show-more`}
            disabled={cut.pending}
            onclick={() => showMore(group)}
          >
            {cut.pending ? "loading…" : `show ${cut.more} more`}
          </button>
        {/if}
      </p>
    {/snippet}

    {#if composerOpen}
      <NewTicketComposer
        code={projectCode}
        onCreated={onCreated}
        onCancel={() => (composerOpen = false)}
      />
    {/if}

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
            <!-- TCK-0054: numeric wire value, R-prefixed display label. -->
            <option value={String(release)}>{`R${release}`}</option>
          {/each}
        </select>
      </label>
      <label>
        find
        <!-- TCK-0054: human placeholder; the kbd / hint (the shortcut is
             real — onBoardKeydown) yields as soon as there's text. The
             3+ chars server-side rule lives in the tooltip. -->
        <span class="findwrap">
          <input
            data-testid="filter-text"
            type="search"
            placeholder="Filter titles…"
            title="3+ chars goes server-side"
            value={filters.q}
            oninput={(event) => setFilter("q", event.currentTarget.value)}
          />
          {#if filters.q.length === 0}<kbd class="findhint">/</kbd>{/if}
        </span>
      </label>
      <!-- TCK-0059: the in-column grouping lens — none/theme (the release
           option went with the version-sort features, TCK-0080). A view
           lens: setFilter rides the URL sync, the model consumes it, the
           fetches never do. Per-session (no localStorage): absence IS
           the default. -->
      <label>
        group
        <select
          data-testid="group-select"
          value={filters.group}
          onchange={(event) => setFilter("group", event.currentTarget.value as GroupMode)}
        >
          <option value="none">no grouping</option>
          <option value="theme">by theme</option>
        </select>
      </label>
      {#if hasActiveFilters}
        <button type="button" data-testid="filter-clear" onclick={clearFilters}>clear</button>
      {/if}
    </div>

    {#if !openQuery?.data && !closedQuery?.data}
      <!-- G5 (TCK-0036): bones first, words for AT/tests. -->
      <div class="loading" data-testid="board-loading" role="status">
        <p class="sr">loading…</p>
        <div class="columns open-grid">
          {#each ["idea", "backlog", "todo", "doing"] as skelCol (skelCol)}
            <section class="column">
              <!-- Real column names, visually hidden: the shimmer bone is
                   decoration, but the heading still SAYS which lane it is. -->
              <h2>
                <span class="tk-skel-line" style="width:3.5rem"></span>
                <span class="sr">{skelCol}</span>
              </h2>
              <div class="body">
                {#each [0, 1] as ghost (ghost)}
                  <div class="tk-skel-card">
                    <span class="tk-skel-line" style="width:40%"></span>
                    <span class="tk-skel-line" style="width:85%"></span>
                  </div>
                {/each}
              </div>
            </section>
          {/each}
        </div>
      </div>
    {:else if boardEmpty && !hasActiveFilters}
      <!-- B3 (TCK-0035): a genuinely EMPTY project teaches the loop —
           create right here, or learn the CLI twin. -->
      <div class="empty-state" data-testid="board-empty-new">
        <p class="headline">no tickets yet — create the first one</p>
        <button type="button" class="primary" data-testid="board-empty-create" onclick={() => (composerOpen = true)}>
          + New ticket
        </button>
        <p class="dim">from the CLI: <code>ticket task new "…"</code></p>
      </div>
    {:else if boardEmpty}
      <!-- B3: filters active — say what is active, offer the way out. -->
      <div class="empty-state" data-testid="board-empty">
        <p class="headline" data-testid="board-empty-text">
          no tickets match
          {#if filters.theme}theme “{filters.theme}”{/if}
          {#if filters.release}release {`R${filters.release}`}{/if}
          {#if filters.q}“{filters.q}”{/if}
        </p>
        <button type="button" data-testid="filter-clear" onclick={clearFilters}>clear filters</button>
      </div>
    {:else}
      <div class="workspace">
        <div class="columns open-grid">
          {#each model.open as col (col.status)}
            {@render columnView(col, true)}
          {/each}
          {#if model.other}
            {@render columnView(model.other, false)}
          {/if}
        </div>
        {#if openTruncation}
          {@render truncationView("open", openTruncation)}
        {/if}
      </div>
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
        <!-- B3: zero-count closed sub-columns are noise; only non-empty ones render. -->
        <div class="columns">
          {#each model.closed.filter((col) => col.tickets.length > 0) as col (col.status)}
            {@render columnView(col, true)}
          {/each}
        </div>
      {/if}
      {#if closedTruncation}
        <!-- TCK-0092: the window holds the NEWEST closes (server order);
             "show more" reaches further back — only while expanded, the
             collapsed group shows the count alone. -->
        {@render truncationView("closed", closedTruncation, closedExpanded)}
      {/if}
    </section>

    {#if conflict}
      <div class="conflict" data-testid="board-conflict">
        <p class="note">move committed — sync conflicts remain:</p>
        <ConflictCommands commands={conflict.commands} reason={conflict.reason} />
      </div>
    {/if}

    {#if selectedIds.size > 1}
      <!-- TCK-0058: the bulk action bar — present only ABOVE one selected
           card, fixed bottom-LEFT so the toasts (bottom-right) keep their
           lane. Each select is a one-shot action trigger: it fires the
           bulk runner and re-seats on its placeholder; while the loop
           runs the controls disable and the N / M… line tracks it. -->
      <div class="bulkbar" role="toolbar" aria-label="bulk actions" data-testid="bulk-bar">
        <span class="bulk-count" aria-live="polite" data-testid="bulk-count">{selectedIds.size} selected</span>
        {#if bulkRunning}
          <span class="bulk-progress" data-testid="bulk-progress">{bulkDone} / {bulkTotal}…</span>
        {/if}
        <label>
          status
          <select
            data-testid="bulk-status"
            disabled={bulkRunning}
            value=""
            onchange={(event) => {
              const to = event.currentTarget.value;
              event.currentTarget.value = "";
              if (to !== "") bulkStatus(to);
            }}
          >
            <option value="" hidden>—</option>
            {#each STATUS_ORDER as status (status)}
              <option value={status}>{status}</option>
            {/each}
          </select>
        </label>
        <label>
          theme
          <select
            data-testid="bulk-theme"
            disabled={bulkRunning}
            value=""
            onchange={(event) => {
              const picked = event.currentTarget.value;
              event.currentTarget.value = "";
              if (picked === "") return;
              bulkTheme(picked === "__clear__" ? null : picked);
            }}
          >
            <option value="" hidden>—</option>
            <!-- the "clear" option: null is unwireable in a select, so the
                 sentinel routes to bulkTheme(null) -->
            <option value="__clear__">no theme</option>
            {#each themes.data ?? [] as theme (theme.slug)}
              <option value={theme.slug}>{theme.slug}</option>
            {/each}
          </select>
        </label>
        <label>
          release
          <select
            data-testid="bulk-release"
            disabled={bulkRunning}
            value=""
            onchange={(event) => {
              const picked = event.currentTarget.value;
              event.currentTarget.value = "";
              if (picked === "") return;
              bulkRelease(picked === "__clear__" ? null : Number(picked));
            }}
          >
            <option value="" hidden>—</option>
            <option value="__clear__">no release</option>
            {#each releases as release (release)}
              <option value={String(release)}>{`R${release}`}</option>
            {/each}
          </select>
        </label>
        <button type="button" data-testid="bulk-clear" disabled={bulkRunning} onclick={clearSelection}>
          clear
        </button>
      </div>
    {/if}
  {/if}

  <div class="toasts" aria-live="polite">
    {#each toasts as entry (entry.id)}
      <p class="toast" data-testid="board-toast">
        {entry.text}
        {#if entry.action}
          <button type="button" onclick={entry.action.run}>{entry.action.label}</button>
        {/if}
      </p>
    {/each}
  </div>
</section>

<style>
  h1 {
    font-size: var(--tk-font-size-lg);
    margin: 0 0 var(--tk-space-4);
  }
  h2 {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
    margin: 0 0 var(--tk-space-2);
    text-transform: lowercase;
  }
  .hdot {
    border-radius: 50%;
    flex: none;
    height: 8px;
    width: 8px;
  }
  .board {
    /* B2 (TCK-0035): the open workspace fills the viewport under the
       shell chrome (~7rem: top bar, h1, filters) so drags and scans do
       not dead-end in empty page. dvh (TCK-0078 F6): mobile toolbars
       make vh lie — the dynamic viewport height is the honest one where
       supported. Under a phone-width viewport the fixed height is
       dropped entirely (the wrapping filter block breaks the 7rem
       arithmetic) and the page scrolls naturally. */
    display: flex;
    flex-direction: column;
    height: calc(100vh - 7rem);
    height: calc(100dvh - 7rem);
  }
  @media (max-width: 48rem) {
    .board {
      height: auto;
    }
    .workspace {
      min-height: 0;
    }
  }
  .workspace {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 16rem;
    /* TCK-0078 (F5, q-000014): the lanes stay swipeable — a right-edge
       fade (over the cut-off next lane) says so. Painted OVER the grid
       (pointer-events none) instead of masking the scroll container, so
       a narrow desktop window's mouse-DnD ghost is never masked. */
    position: relative;
  }
  @media (pointer: coarse) {
    .workspace::after {
      background: linear-gradient(to left, var(--tk-bg), transparent);
      content: "";
      pointer-events: none;
      position: absolute;
      right: 0;
      top: 0;
      bottom: 0;
      width: 1.25rem;
    }
    /* Gentle lane snapping: a swipe settles a lane into view instead of
       parking between columns. */
    .columns {
      scroll-snap-type: x proximity;
    }
    .columns .column {
      scroll-snap-align: start;
    }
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
  .findwrap {
    position: relative;
  }
  .findwrap input {
    padding-right: 2.4rem; /* the kbd hint's lane — text never runs under it */
    width: 13rem;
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
    right: var(--tk-space-2);
    top: 50%;
    transform: translateY(-50%);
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
    /* B2: columns NEVER stretch to absurd widths when few are open
       (the old closed-group 700px cards) — equal capped lanes instead. */
    grid-auto-columns: minmax(230px, 420px);
    grid-auto-flow: column;
    overflow-x: auto;
    padding-bottom: var(--tk-space-3);
  }
  .open-grid {
    align-items: stretch; /* columns FILL the workspace vertically */
    flex: 1;
    min-height: 0; /* let .column bodies scroll inside the workspace */
  }
  .open-grid .column,
  .open-grid .body {
    max-height: 100%;
  }
  .open-grid .body {
    overflow-y: auto;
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
  /* TCK-0059: one grouped section — a small header row (name/dot, count,
     chevron) over its cards. The head is a real button (the collapse
     control) styled down to the column's h2 tone. */
  .group {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
  }
  .group-head {
    align-items: center;
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    display: flex;
    font: inherit;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-1);
    padding: 0;
    text-align: left;
    text-transform: lowercase;
  }
  .group-head:hover {
    color: var(--tk-text);
  }
  .group-head .chev {
    flex: none;
  }
  .count {
    color: var(--tk-text-muted);
  }
  /* B3 (TCK-0035): two honest empty states — new project vs. filters. */
  .empty-state {
    border: 1px dashed var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    margin-top: var(--tk-space-4);
    max-width: 30rem;
    padding: var(--tk-space-5);
    text-align: center;
  }
  .empty-state .headline {
    color: var(--tk-text);
    font-size: var(--tk-font-size);
    margin: 0;
  }
  .empty-state .dim {
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .empty-state code {
    font-family: var(--tk-font-mono);
    overflow-wrap: anywhere;
  }
  .empty-state button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    justify-content: center;
    margin: 0 auto;
    padding: var(--tk-space-1) var(--tk-space-3);
  }
  .empty-state button.primary {
    background: var(--tk-accent);
    border-color: var(--tk-accent);
    color: var(--tk-on-accent);
  }
  .truncated {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-2) 0 0;
  }
  .show-more {
    background: none;
    border: none;
    color: var(--tk-accent);
    cursor: pointer;
    font: inherit;
    padding: 0;
    text-decoration: underline;
  }
  .show-more:disabled {
    color: var(--tk-text-muted);
    cursor: progress;
    text-decoration: none;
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
  /* TCK-0058: the bulk action bar — bottom-LEFT (the toasts own the
     bottom-right), the muted surface vocabulary, under the toasts'
     z-order so a landing toast is never hidden. */
  .bulkbar {
    align-items: center;
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    bottom: calc(var(--tk-space-4) + env(safe-area-inset-bottom, 0px));
    box-shadow: 0 4px 16px rgb(0 0 0 / 12%);
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-3);
    left: calc(var(--tk-space-4) + env(safe-area-inset-left, 0px));
    max-width: min(42rem, calc(100vw - 2 * var(--tk-space-4)));
    padding: var(--tk-space-2) var(--tk-space-3);
    position: fixed;
    z-index: 150;
  }
  .bulkbar .bulk-count {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    white-space: nowrap;
  }
  .bulkbar .bulk-progress {
    font-size: var(--tk-font-size-sm);
  }
  .bulkbar label {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
  }
  .bulkbar select,
  .bulkbar button {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  .bulkbar button {
    cursor: pointer;
  }
  .bulkbar button:hover:not(:disabled) {
    border-color: var(--tk-accent);
  }
  .bulkbar select:disabled,
  .bulkbar button:disabled {
    color: var(--tk-text-muted);
    cursor: default;
    opacity: 0.6;
  }
  .toasts {
    bottom: calc(var(--tk-space-4) + env(safe-area-inset-bottom, 0px));
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    position: fixed;
    right: calc(var(--tk-space-4) + env(safe-area-inset-right, 0px));
    z-index: 200;
  }
  .toast {
    align-items: center;
    background: var(--tk-text);
    border-radius: var(--tk-radius);
    color: var(--tk-bg);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
    margin: 0;
    max-width: min(28rem, calc(100vw - 2 * var(--tk-space-4)));
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  .toast button {
    background: none;
    border: 1px solid currentcolor;
    border-radius: var(--tk-radius);
    color: inherit;
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0 var(--tk-space-2);
  }
  .error {
    color: var(--tk-danger);
  }
  .sr {
    height: 1px;
    margin: 0;
    overflow: hidden;
    position: absolute;
    width: 1px;
  }
</style>
