<script lang="ts">
  // Board route (/:code) — the interactive kanban (TCK-0024): four open
  // columns + a collapsed-by-default Closed group, pointer DnD with
  // optimistic PATCH + rollback, a kebab menu as the keyboard/AT move
  // path, URL-synced filters, and SSE-driven freshness (the feed's
  // invalidation map refetches these queries; TCK-0097: the card badges
  // ride the list rows' counts — no per-card fetch).
  //
  // TCK-0098 (board UX pass): capped-width lanes (empty ones shrink to a
  // narrow drop lane), done/canceled as columns on the right behind a
  // collapsible Closed rail (collapsed, the rail itself is a drop target
  // for done), one compact filter toolbar with an active-filter count,
  // per-column "+" creation into a popover composer, card links, the
  // grown card menu (top/bottom, theme, brief, delete), and h/l + c.
  //
  // TCK-0110: any open lane folds into a rail (still a drop target).
  // TCK-0111: the PEEK — a plain card click (or Space on the cursor)
  // opens the ticket's detail in a floating right-hand drawer over the
  // board; j/k/h/l keep driving the cursor and the peek follows it. Its
  // id lives in `?peek=` (opening pushes one history entry, so Back
  // closes it; following replaces), Esc closes it, Enter / "Open full
  // page" still route to the detail page.
  //
  // Data: TWO list fetches — `status=open` and `status=closed` (the group
  // words). The GET default scope is open-only and repeated `status`
  // params intersect, so one request cannot cover all six columns.
  //
  // TCK-0116 (parent tickets): cards carry the parent chip / progress /
  // mismatch badge from the rows; toasts hold up to two actions — a move
  // whose response carries §4.4 parent hints toasts the hint text with
  // Undo plus the fix ("Move P to S" / "Close P" / "Reopen P"); a bulk
  // move appends at most one suggestion per parent to its summary toast,
  // re-checked against each parent's state after the batch (a parent
  // closed together with all its children says nothing). The `?parent=`
  // filter keeps a parent's direct children (a removable chip in the
  // toolbar, counted and cleared with the others).
  import { untrack } from "svelte";
  import { taskBrief, taskDelete, taskRestore, taskShow, taskUpdate, tasksList } from "../api/tasks.ts";
  import {
    bulkFixLabel,
    dedupeHints,
    describeHint,
    fixFor,
    hintsOf,
    hintTexts,
    reconcileHint,
    type FixAction,
    type ParentHint,
  } from "../lib/parents.ts";
  import { requestParentPicker } from "../lib/relationsCommands.svelte.ts";
  import { themesList } from "../api/registry.ts";
  import { invalidate, useQuery, projectKey, type QueryEntry } from "../state/queries.svelte.ts";
  import { ConflictError, isStaleWrite } from "../api/envelope.ts";
  import type { ParentCounts, TaskListData, ThemeRow, Ticket, TicketRow } from "../api/types.ts";
  import { invalidateTaskLists, type ProjectFeed } from "../events/feed.svelte.ts";
  import Detail from "./Detail.svelte";
  import {
    LIST_WINDOW,
    activeFilterCount,
    boardFiltersSearch,
    boardListKey,
    boardListQuery,
    matchesFilters,
    parseBoardFilters,
    type BoardFilters,
  } from "../lib/boardFilters.ts";
  import {
    applyMoveResponse,
    buildBoard,
    claimMove,
    effectiveStatus,
    isCurrentMove,
    OPEN_STATUSES,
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
  import { columnStep, prune, rangeTo, toggle } from "../lib/boardSelection.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { help } from "../lib/help.svelte.ts";
  import { palette } from "../lib/palette.svelte.ts";
  import { STATUS_ORDER, statusColor } from "../lib/statusColor.ts";

  let { code, feed }: { code: string; feed: ProjectFeed } = $props();

  // Captured ONCE: the shell remounts the board per navigation
  // (`{#key route}`), so a same-instance code change is not a supported
  // transition — same pattern as Detail.svelte's id capture.
  const projectCode = untrack(() => code);

  // --- filters (URL-synced) ---------------------------------------------------------

  // Column order (TCK-0080) is the tickets' own `card_rank` — server
  // state, not a view preference; there is nothing left to seed.
  const filters = $state(parseBoardFilters(location.search));

  // TCK-0111: the peeked ticket rides the URL beside the filters.
  let peekId = $state<string | null>(new URLSearchParams(location.search).get("peek"));

  function boardUrl(): string {
    const params = new URLSearchParams(boardFiltersSearch(filters));
    if (peekId !== null) params.set("peek", peekId);
    const search = params.toString();
    return search ? `/${projectCode}?${search}` : `/${projectCode}`;
  }

  function syncUrl(): void {
    history.replaceState(null, "", boardUrl());
  }

  function setFilter<K extends keyof BoardFilters>(key: K, value: BoardFilters[K]): void {
    filters[key] = value;
    syncUrl();
  }

  let hasActiveFilters = $derived(
    filters.theme !== null || filters.release !== null || filters.q.length > 0 || !!filters.parent,
  );
  // TCK-0098: the toolbar's "N filters" chip beside Clear (group excluded).
  let filterCount = $derived(activeFilterCount(filters));

  function clearFilters(): void {
    filters.theme = null;
    filters.release = null;
    filters.q = "";
    filters.parent = null;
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

  // TCK-0092: the closed group's list window — the API default (50) until
  // "show more" widens it by another LIST_WINDOW (a wider `limit` = a new
  // cache key; SSE invalidation refetches whichever window is mounted).
  // Per board instance, never persisted. The window is the newest closes:
  // the API orders Closed-only scopes by `closed_at` DESC, so widening
  // reaches further back in time. TCK-0117: the open group has no window.
  let closedWindow = $state(LIST_WINDOW);
  // The entry a widening swapped OUT, held (with its window-free filter
  // key) so the columns keep rendering it until the wider fetch lands —
  // no empty-column flash. Only consulted while the filters still match.
  type HeldWindow = { base: string; entry: QueryEntry<TaskListData> };
  let held = $state.raw<HeldWindow | null>(null);

  $effect(() => {
    const closedLimit = closedWindow;
    const openParams = boardListQuery(filters, "open");
    const closedParams = boardListQuery(filters, "closed", closedLimit);
    let cleanup = (): void => {};
    untrack(() => {
      const nextOpen = useQuery<TaskListData>(
        projectKey(projectCode, boardListKey(filters, "open")),
        () => tasksList(openParams),
      );
      const nextClosed = useQuery<TaskListData>(
        projectKey(projectCode, boardListKey(filters, "closed", closedLimit)),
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

  /** The closed list data: the mounted window's, else (mid-widening) the
   * held narrower window's while it still answers the same filters. */
  function closedGroupData(): TaskListData | undefined {
    if (closedQuery?.data) return closedQuery.data;
    if (held && held.base === boardListKey(filters, "closed")) return held.entry.data;
    return undefined;
  }
  let openData = $derived(openQuery?.data);
  let closedData = $derived(closedGroupData());
  let openRows = $derived(openData?.rows ?? []);
  let closedRows = $derived(closedData?.rows ?? []);

  /** "show more" (TCK-0092): widen the closed window by LIST_WINDOW. */
  function showMore(): void {
    // Hold the window being swapped out — unless it is itself still
    // loading (a quick double click), then keep the older hold.
    if (closedQuery?.data) {
      held = { base: boardListKey(filters, "closed"), entry: closedQuery };
    }
    closedWindow += LIST_WINDOW;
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

  // Truncation hint (the closed window is 50 until widened): when its
  // response reports a cut, say so and offer "show more" (TCK-0092) — the
  // columns only ever see the window. `pending` = a wider window is in
  // flight (the held narrower one is rendering).
  type Truncation = { shown: number; total: number; more: number; pending: boolean };
  let closedTruncation = $derived.by((): Truncation | null => {
    if (!closedData?.truncated) return null;
    return {
      shown: closedData.shown,
      total: closedData.total,
      more: Math.min(LIST_WINDOW, closedData.total - closedData.shown),
      // In flight only — a failed wider fetch re-enables the control.
      pending: !closedQuery?.data && closedQuery?.loading === true,
    };
  });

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
  // G4 (TCK-0034): toasts may carry an UNDO action — a move's counter-move.
  // TCK-0116: up to TWO actions (Undo + the parent-hint fix).
  type ToastAction = { label: string; run: () => void; testid?: string };
  let toasts = $state<{ id: number; text: string; actions: ToastAction[] }[]>([]);
  let toastSeq = 0;

  function toast(text: string, ...actions: Array<ToastAction | undefined>): void {
    const id = ++toastSeq;
    const kept = actions.filter((action): action is ToastAction => action !== undefined).slice(0, 2);
    toasts = [...toasts, { id, text, actions: kept }];
    setTimeout(() => {
      toasts = toasts.filter((entry) => entry.id !== id);
    }, kept.some((action) => action.testid === "toast-fix") ? 9000 : 5000);
  }

  function dismissToast(id: number): void {
    toasts = toasts.filter((entry) => entry.id !== id);
  }

  // --- parent hints (TCK-0116) -----------------------------------------------------------

  /** The fix button for a hint (`undefined` when none fired). */
  function fixAction(hints: ParentHint[]): ToastAction | undefined {
    const first = hints[0];
    if (!first) return undefined;
    const fix = fixFor(first);
    return { label: fix.label, run: () => void applyFix(fix), testid: "toast-fix" };
  }

  /** `label` + the response's parent-hint lines (when any fired). */
  function withHintText(label: string, data: unknown): string {
    const lines = hintTexts(data);
    return lines.length > 0 ? `${label}\n${lines.join("\n")}` : label;
  }

  /** Move a parent to its suggestion: the board's guarded move when the
   * parent's card is on the board (its own toast + Undo), else a plain
   * PATCH and a list refresh (a filtered board may not hold the parent). */
  async function applyFix(fix: FixAction): Promise<void> {
    if ([...openRows, ...closedRows].some((row) => row.id === fix.parent)) {
      await moveTicket(fix.parent, fix.to);
      return;
    }
    try {
      const result = await taskUpdate(fix.parent, JSON.stringify({ status: fix.to }));
      invalidateTaskLists();
      invalidate(`/api/tasks/${fix.parent}`);
      toast(withHintText(`${fix.parent} → ${fix.to}`, result), fixAction(hintsOf(result)));
    } catch (error) {
      if (error instanceof ConflictError) invalidate("/api/tasks");
      toast((error as Error).message);
    }
  }

  async function applyFixes(fixes: FixAction[]): Promise<void> {
    for (const fix of fixes) await applyFix(fix);
  }

  /** After a bulk move: keep one hint per parent, then re-read each
   * hinted parent and drop the ones the batch left consistent (e.g. the
   * parent closed together with all its children). */
  async function settleBulkHints(collected: ParentHint[]): Promise<ParentHint[]> {
    const out: ParentHint[] = [];
    for (const hint of dedupeHints(collected)) {
      try {
        const data = await taskShow(hint.parent);
        if (data.deleted) continue;
        const fresh = reconcileHint(hint, {
          status: data.ticket.status,
          children: (data.children ?? []).map((child) => child.status),
        });
        if (fresh) out.push(fresh);
      } catch {
        out.push(hint); // cannot re-check: the server's own hint stands
      }
    }
    return out;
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
    | { kind: "applied"; ticket: Ticket; seq: number; data: unknown }
    | { kind: "stale" } // superseded: a newer move owns the card
    | { kind: "conflict" } // 409 ok:true — committed, panel surfaced
    | { kind: "failed"; error: unknown };

  async function patchTicket(
    id: string,
    patch: Record<string, unknown>,
    orderBefore?: string | null,
  ): Promise<PatchResult> {
    // TCK-0137: a status move is a checked write against the row's
    // revision — unless an earlier move of this card is still in flight
    // (its response will move the revision; the guard would trip on our
    // own write). Pure reorders never move the revision, so they carry no
    // check (order is not content).
    const quiet = overrides[id] === undefined && orderOverrides[id] === undefined;
    const revision = rowById.get(id)?.revision;
    const body: Record<string, unknown> =
      typeof patch.status === "string" && quiet && revision
        ? { ...patch, expect_revision: revision }
        : patch;
    const seq = claimMove(moveSeqs, id); // this move's guard token
    // Only status is a board-visual field (the card jumps columns); the
    // other merge fields ride the authoritative response instead.
    const to = typeof patch.status === "string" ? patch.status : null;
    if (to !== null) overrides[id] = to; // optimistic
    if (patch.position !== undefined) orderOverrides[id] = orderBefore ?? null;
    try {
      // The raw merge-patch body IS the CLI patch; the server owns
      // closed_at (SPEC §4.1) and the card_rank (TCK-0080).
      const result = await taskUpdate(id, JSON.stringify(body));
      mergeIntoQueries(result.ticket, seq);
      // TCK-0116: a parent's counts / suggestion live on OTHER rows — a
      // hinted move refreshes the lists (SSE would too, a beat later).
      if (hintsOf(result).length > 0 || (to !== null && rowById.get(id)?.parent)) invalidateTaskLists();
      return { kind: "applied", ticket: result.ticket, seq, data: result };
    } catch (error) {
      if (!isCurrentMove(moveSeqs, id, seq)) return { kind: "stale" }; // superseded: the newer move owns the rollback
      if (to !== null) delete overrides[id]; // revert: the card snaps back
      if (patch.position !== undefined) delete orderOverrides[id];
      if (isStaleWrite(error)) {
        // TCK-0137: the card changed elsewhere — nothing written; the
        // card snapped back, the lists reload.
        invalidateTaskLists();
        return {
          kind: "failed",
          error: new Error(`${id} changed elsewhere — the board reloaded; move it again`),
        };
      }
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
        toast(
          withHintText(label, result.data),
          { label: "Undo", run: () => void moveTicket(id, from) },
          fixAction(hintsOf(result.data)),
        );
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
    const hints: ParentHint[] = [];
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
        if (result.kind === "applied") hints.push(...hintsOf(result.data));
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
    // TCK-0116: at most one suggestion per parent, re-checked after the
    // batch; one fix button (several parents → "Fix N parents").
    const settledHints = hints.length > 0 ? await settleBulkHints(hints) : [];
    const fixLabel = bulkFixLabel(settledHints);
    const text = [summary(undo.length), ...settledHints.map(describeHint)].join("\n");
    toast(
      text,
      undo.length > 0 ? { label: "Undo", run: () => void replayBulkUndo(undo) } : undefined,
      fixLabel
        ? { label: fixLabel, run: () => void applyFixes(settledHints.map(fixFor)), testid: "toast-fix" }
        : undefined,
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

  // --- card menu verbs (TCK-0098) -------------------------------------------------------
  // Every verb rides an existing wire path: the rank PATCH (TCK-0080's
  // `position: "top"|"bottom"` — open columns only, closed columns carry
  // no rank), the merge-patch theme field, the brief route (TCK-0064),
  // and the soft DELETE (restorable — the toast's Undo is the restore
  // route, the CLI twin is `ticket task <ID> restore`).

  /** Move to top / bottom of the card's own column — the same guarded
   * reorder path as a same-column drag (optimistic order override until
   * the authoritative rank lands). */
  async function moveToEdge(ticket: Ticket, edge: "top" | "bottom"): Promise<void> {
    const column = model.open.find((col) => col.status === ticket.status);
    // The optimistic slot: before the column's first OTHER card (top), or
    // the tail (bottom) — what the server's rank write will produce.
    const before =
      edge === "top" ? (column?.tickets.find((entry) => entry.id !== ticket.id)?.id ?? null) : null;
    conflict = null;
    const result = await patchTicket(ticket.id, { position: edge }, before);
    if (result.kind === "failed") toast((result.error as Error).message);
  }

  /** Set (or clear, null) the card's theme — undoable for its toast. */
  async function setTicketTheme(ticket: Ticket, slug: string | null): Promise<void> {
    const from = ticket.theme;
    if (from === slug) return;
    conflict = null;
    const result = await patchTicket(ticket.id, { theme: slug });
    if (result.kind === "applied") {
      if (isCurrentMove(moveSeqs, ticket.id, result.seq)) {
        const label = slug === null ? `${ticket.id}: theme cleared` : `${ticket.id} → theme ${slug}`;
        toast(label, {
          label: "Undo",
          run: () => void setTicketTheme({ ...ticket, theme: slug }, from),
        });
      }
    } else if (result.kind === "failed") {
      toast((result.error as Error).message);
    }
  }

  /** The detail page's Copy brief, from the card: fetch, then clipboard. */
  async function copyBrief(ticket: Ticket): Promise<void> {
    try {
      const data = await taskBrief(ticket.id);
      await navigator.clipboard.writeText(data.brief);
      toast(`copied the ${ticket.id} brief`);
    } catch (error) {
      toast(`copy failed: ${(error as Error).message}`);
    }
  }

  /** Drop a row from both mounted windows at once (the soft delete's
   * immediate effect — the SSE/refetch then confirms it). */
  function dropRow(id: string): void {
    for (const query of [openQuery, closedQuery]) {
      if (!query?.data) continue;
      const rows = query.data.rows.filter((entry) => entry.id !== id);
      if (rows.length !== query.data.rows.length) {
        query.data = { ...query.data, rows, total: Math.max(0, query.data.total - 1), shown: rows.length };
      }
    }
  }

  /** Soft delete behind a confirm; the toast's Undo restores. */
  async function deleteTicket(ticket: Ticket): Promise<void> {
    const sure = confirm(
      `Delete ${ticket.id} — “${ticket.title}”?\n\nIt is a soft delete: Undo, or \`ticket task ${ticket.id} restore\`, brings it back.`,
    );
    if (!sure) return;
    try {
      const data = await taskDelete(ticket.id);
      dropRow(ticket.id);
      invalidate("/api/tasks");
      toast(
        withHintText(`deleted ${ticket.id}`, data),
        { label: "Undo", run: () => void restoreTicket(ticket.id) },
        fixAction(hintsOf(data)),
      );
    } catch (error) {
      toast((error as Error).message);
    }
  }

  async function restoreTicket(id: string): Promise<void> {
    try {
      const data = await taskRestore(id);
      invalidate("/api/tasks");
      toast(withHintText(`restored ${id}`, data), fixAction(hintsOf(data)));
    } catch (error) {
      toast((error as Error).message);
    }
  }

  // The Set theme page's rows: slug identity, registry display name.
  let themeOptions = $derived((themes.data ?? []).map((row) => ({ slug: row.slug, name: row.name })));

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

  // --- collapsible open lanes (TCK-0110, localStorage per project) ---------------------
  // Any open lane folds into a narrow rail (the Closed rail's look) that
  // stays a drop target for its status. Collapsed lanes are out of the
  // cursor's reach (cursorColumns walks them as empty — h/l skip them).

  const lanesKey = `ticket.spa.board.${projectCode}.collapsedLanes`;

  function readCollapsedLanes(): Record<string, boolean> {
    try {
      const raw = JSON.parse(localStorage.getItem(lanesKey) ?? "[]");
      return Array.isArray(raw) ? Object.fromEntries(raw.map((status) => [String(status), true])) : {};
    } catch {
      return {};
    }
  }

  let collapsedLanes = $state<Record<string, boolean>>(readCollapsedLanes());

  function toggleLane(status: string): void {
    collapsedLanes[status] = !collapsedLanes[status];
    try {
      const folded = Object.keys(collapsedLanes).filter((key) => collapsedLanes[key]);
      localStorage.setItem(lanesKey, JSON.stringify(folded));
    } catch {
      // storage unavailable (private mode) — the toggle still works in-memory
    }
  }

  // --- peek drawer (TCK-0111) ------------------------------------------------------------
  // Opening from closed PUSHES (Back closes it); swapping the peeked
  // ticket REPLACES. Both ask the embedded detail's leave guard first —
  // a dirty description must never vanish under a j/k.

  // True while the current history entry is the one this board pushed
  // for the peek: closing then steps BACK over it (no dangling entry).
  let peekPushed = false;

  function showPeek(id: string): void {
    if (peekId === id) return;
    if (peekId !== null && !router.canLeave()) return;
    const opening = peekId === null;
    peekId = id;
    if (opening) {
      history.pushState(null, "", boardUrl());
      peekPushed = true;
    } else syncUrl();
  }

  function closePeek(): void {
    if (peekId === null || !router.canLeave()) return;
    peekId = null;
    if (peekPushed) {
      peekPushed = false;
      history.back(); // lands on the pre-peek entry (same route: no remount)
    } else syncUrl();
  }

  function onCardPeek(ticket: Ticket): void {
    selectedId = ticket.id;
    anchorId = ticket.id;
    showPeek(ticket.id);
  }

  // Back/forward between the peek entries: the router keeps the board
  // mounted (same route), so read the param here.
  function onPopState(): void {
    peekPushed = false;
    peekId = new URLSearchParams(location.search).get("peek");
    // Filters are replaceState-only (never history entries): re-assert
    // the live ones over whatever the older entry carried.
    syncUrl();
  }

  // The peek follows the cursor (j/k/h/l, clicks).
  $effect(() => {
    const id = selectedId;
    untrack(() => {
      if (peekId !== null && id !== null && id !== peekId) showPeek(id);
    });
  });

  // --- list view (TCK-0112, localStorage per project) -----------------------------------
  // The same model as the lanes, rendered as status sections of one-line
  // rows: the open statuses most-active first (doing → idea, the lanes'
  // order reversed), the unknown-status bucket, then done/canceled.
  // Section folds are list-only: done/canceled start folded, the rest
  // open; an explicit toggle is remembered.

  const viewKey = `ticket.spa.board.${projectCode}.view`;
  const listFoldKey = `ticket.spa.board.${projectCode}.listFolds`;

  function readStored<T>(key: string, fallback: T, accept: (raw: unknown) => T | null): T {
    try {
      const raw = localStorage.getItem(key);
      if (raw === null) return fallback;
      return accept(JSON.parse(raw)) ?? fallback;
    } catch {
      return fallback;
    }
  }

  function writeStored(key: string, value: unknown): void {
    try {
      localStorage.setItem(key, JSON.stringify(value));
    } catch {
      // storage unavailable (private mode) — the toggle still works in-memory
    }
  }

  type BoardView = "board" | "list";
  let view = $state<BoardView>(
    readStored<BoardView>(viewKey, "board", (raw) => (raw === "list" || raw === "board" ? raw : null)),
  );
  let listFolds = $state<Record<string, boolean>>(
    readStored<Record<string, boolean>>(listFoldKey, {}, (raw) =>
      raw !== null && typeof raw === "object" && !Array.isArray(raw) ? (raw as Record<string, boolean>) : null,
    ),
  );

  function setView(next: BoardView): void {
    view = next;
    writeStored(viewKey, next);
  }

  function listFolded(status: string): boolean {
    return listFolds[status] ?? !OPEN_STATUSES.includes(status);
  }

  function toggleListFold(status: string): void {
    listFolds[status] = !listFolded(status);
    writeStored(listFoldKey, listFolds);
  }

  let listSections = $derived([...model.open].reverse().concat(model.other ? [model.other] : [], model.closed));

  // --- creation (G1, TCK-0033) -----------------------------------------------------------

  // TCK-0098: the composer carries a status preset (a column's "+", or
  // the `c` key from a cursor in an open column); the theme preset is
  // always the active theme filter. null = closed.
  // TCK-0116: plus a parent preset (`+ New child`).
  let composer = $state<{ status: string; parent: string | null } | null>(null);
  let composerOpen = $derived(composer !== null);

  function openComposer(status = "todo", parent: string | null = null): void {
    composer = { status, parent };
  }

  $effect(() => {
    const request = consumeNewTicketRequest();
    if (request) untrack(() => openComposer("todo", request.parent));
  });

  // --- parent verbs (TCK-0116) ------------------------------------------------------------

  let rowById = $derived.by(() => {
    const map = new Map<string, TicketRow>();
    for (const row of [...openRows, ...closedRows]) map.set(row.id, row);
    return map;
  });

  /** Open a parent the way a card opens: peek on the board. */
  function openParent(parentId: string): void {
    if (rowById.has(parentId)) {
      selectedId = parentId;
      anchorId = parentId;
    }
    showPeek(parentId);
  }

  /** Set parent…: the peek's relations picker, preset to the Parent kind. */
  function setParentFor(ticket: Ticket): void {
    requestParentPicker(ticket.id);
    selectedId = ticket.id;
    anchorId = ticket.id;
    showPeek(ticket.id);
  }

  function showChildren(parentId: string): void {
    setFilter("parent", parentId);
  }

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
          if (cmd.parent !== undefined) setFilter("parent", cmd.parent ?? null);
          break;
        case "clear-filters":
          clearFilters();
          break;
        case "toggle-closed":
          toggleClosed();
          break;
        case "set-parent": {
          const row = selectedId ? rowById.get(selectedId) : undefined;
          if (row) setParentFor(row);
          break;
        }
        case "new-child":
          if (selectedId) openComposer("todo", selectedId);
          break;
        case "open-parent": {
          const parent = selectedId ? rowById.get(selectedId)?.parent : null;
          if (parent) openParent(parent);
          break;
        }
      }
    }
  });

  /** The composer landed one: reveal it if active filters would hide
   * it, then toast. The lists refetch via the tasks-family sweep. */
  function onCreated(id: string, ticket: Ticket, data?: unknown, parent: string | null = null): void {
    composer = null;
    // TCK-0098: the composer inherits the theme filter, so a create
    // usually stays in view — clear only filters that would hide it.
    if (hasActiveFilters && !matchesFilters({ ...ticket, parent }, filters)) clearFilters();
    invalidate("/api/tasks");
    // TCK-0116: a child created under a parent may fire the parent rule.
    toast(withHintText(`created ${id}`, data), fixAction(hintsOf(data)));
  }

  // --- pointer DnD ---------------------------------------------------------------------
  // The ghost IS the card element (position:fixed — applied INLINE in
  // onDragStart, see there — pointer-events:none), so elementFromPoint
  // during a drag hit-tests the COLUMN and the CARDS underneath.
  // Drop targets: column sections (header + body) of the six canonical
  // columns — and, TCK-0098, the COLLAPSED Closed rail (data-drop=done:
  // a drop there closes the card as done without expanding anything) —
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
    element.dataset.dragGhost = ""; // the e2e hook (`[data-drag-ghost]`)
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
    delete current.el.dataset.dragGhost;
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
  // TCK-0098: h/l step the cursor across columns (same row, clamped) and
  // `c` opens the composer (preset to the cursor's open column). No
  // arrow aliases: j/k never had ↑/↓ either, and arrows keep scrolling.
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
   * alt/⌥ = toggle (TCK-0098: ⌘/ctrl-click is the browser's new tab
   * now). Plain clicks never land here: the card opens. */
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

  // The cursor universe is what the column BODIES render: grouped
  // columns walk their sections' cards (collapsed sections are out of
  // reach — the prune effect below then clears a buried cursor);
  // ungrouped columns walk the flat list as always. TCK-0098: kept per
  // column (h/l step across these), flattened for j/k and ranges.
  let cursorColumns = $derived.by(() => {
    const walk = (col: Column): string[] => {
      const ids: string[] = [];
      if (collapsedLanes[col.status]) return ids;
      if (col.groups) {
        for (const group of col.groups) {
          if (collapsedGroups[group.key]) continue;
          for (const ticket of group.tickets) ids.push(ticket.id);
        }
      } else {
        for (const ticket of col.tickets) ids.push(ticket.id);
      }
      return ids;
    };
    if (view === "list") {
      // TCK-0112: the list walks its unfolded sections top to bottom
      // (theme sub-headers there are labels, never folds).
      return listSections
        .filter((col) => !listFolded(col.status))
        .map((col) => col.tickets.map((ticket) => ticket.id));
    }
    const columns = model.open.map(walk);
    if (model.other) columns.push(walk(model.other));
    return columns;
  });
  let orderedIds = $derived(cursorColumns.flat());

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
    boardCommands.selectedParent = selectedId ? (rowById.get(selectedId)?.parent ?? null) : null;
    return () => {
      boardCommands.selectedId = null;
      boardCommands.selectedParent = null;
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
    // Clamped into [0, length) and the list is non-empty: always defined.
    const first = orderedIds[0]!;
    const last = orderedIds[orderedIds.length - 1]!;
    let next: string;
    if (index === -1) {
      next = delta === 1 ? first : last;
    } else {
      const target = index + delta;
      next = target < 0 ? first : target >= orderedIds.length ? last : orderedIds[target]!;
    }
    selectedId = next;
    if (extend) {
      if (anchorId === null) anchorId = index === -1 ? next : orderedIds[index]!;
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
    // TCK-0098: a modal over the board (the shortcut sheet, the palette)
    // owns the keyboard — `c` must not open a composer behind it.
    if (help.open || palette.open) return;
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
    } else if ((event.key === "h" || event.key === "l") && !event.shiftKey && view === "board") {
      // TCK-0098: the column step — same row in the previous/next
      // non-empty column (clamped). A plain step, like j/k: the
      // shift-run anchor re-seats on the new cursor.
      event.preventDefault();
      const next = columnStep(cursorColumns, selectedId, event.key === "l" ? 1 : -1);
      if (next !== null) {
        selectedId = next;
        anchorId = next;
      }
    } else if (event.key === "c" && !event.shiftKey) {
      // TCK-0098: the new-ticket key (the composer's own inputs never see
      // it: typing targets returned above). A cursor resting in an open
      // column presets that status — "c" files the ticket where you are.
      if (drag) return;
      event.preventDefault();
      const status = selectedId
        ? model.open.find((col) => col.tickets.some((ticket) => ticket.id === selectedId))?.status
        : undefined;
      openComposer(status ?? "todo");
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
    } else if (
      event.key === "Enter" &&
      selectedId !== null &&
      !drag &&
      // TCK-0098: a focused link/button (a card link, the kebab, a "+")
      // owns its own Enter — the cursor never hijacks it.
      !(event.target as Element | null)?.closest?.("a, button")
    ) {
      event.preventDefault();
      router.go(`/${projectCode}/t/${encodeURIComponent(selectedId)}`);
    } else if (/^[1-6]$/.test(event.key)) {
      if (drag) return;
      // TCK-0058: with a bulk set active the digit moves EVERY selected
      // card; without one it stays the single-ticket move.
      if (selectedIds.size > 0) {
        event.preventDefault();
        // The key matched [1-6]: one of the six statuses.
        const to = STATUS_ORDER[Number(event.key) - 1]!;
        bulkStatus(to);
      } else if (selectedId !== null) {
        event.preventDefault();
        void moveTicket(selectedId, STATUS_ORDER[Number(event.key) - 1]!);
      }
    } else if (
      event.key === " " &&
      selectedId !== null &&
      !drag &&
      // A focused button owns Space (it activates); a card link does not
      // (links ignore Space), and a clicked card leaves focus on one.
      !(event.target as Element | null)?.closest?.("button, a:not([data-testid='card-open'])")
    ) {
      // TCK-0111: Space toggles the peek on the cursor card.
      event.preventDefault();
      if (peekId === selectedId) closePeek();
      else showPeek(selectedId);
    } else if (event.key === "Escape") {
      if (event.defaultPrevented) return; // a focused surface consumed it
      // TCK-0111: the peek closes first (a floating menu inside it owns
      // its own Esc — never close the drawer from under it).
      if (peekId !== null) {
        if (document.querySelector("[data-bits-floating-content-wrapper]")) return;
        event.preventDefault();
        closePeek();
        return;
      }
      // TCK-0058: two-stage clear — the bulk set first, then the cursor.
      if (selectedIds.size > 0) clearSelection();
      else if (selectedId !== null) selectedId = null;
    }
  }
</script>

<svelte:window onkeydown={onBoardKeydown} onpopstate={onPopState} />

<section class="board" class:split={view === "list" && peekId !== null} data-testid="board">
  <h1 class="tk-page-title">{code} board</h1>

  {#if openQuery?.error && !openData}
    <p class="error" data-testid="board-error">{(openQuery.error as Error).message}</p>
  {:else}
    <!-- TCK-0112: one card snippet for both views — the list renders
         the same component in its "row" variant. -->
    {#snippet card(ticket: Ticket & ParentCounts, variant: "card" | "row" = "card")}
        <TicketCard
          {ticket}
          themeName={ticket.theme ? (themeRows.get(ticket.theme)?.name ?? null) : null}
          themeColor={ticket.theme ? (themeRows.get(ticket.theme)?.color ?? null) : null}
          selected={selectedId === ticket.id}
          picked={selectedIds.has(ticket.id)}
          showTheme={filters.group !== "theme"}
          themes={themeOptions}
          onDragStart={onDragStart}
          onDragMove={onDragMove}
          onDragEnd={onDragEnd}
          onMove={(status) => void moveTicket(ticket.id, status)}
          onCopyId={(ticket) => void copyId(ticket)}
          onCardSelect={onCardSelect}
          onMoveTop={OPEN_STATUSES.includes(ticket.status) ? () => void moveToEdge(ticket, "top") : undefined}
          onMoveBottom={OPEN_STATUSES.includes(ticket.status) ? () => void moveToEdge(ticket, "bottom") : undefined}
          onSetTheme={(slug) => void setTicketTheme(ticket, slug)}
          onCopyBrief={() => void copyBrief(ticket)}
          onDelete={() => void deleteTicket(ticket)}
          onPeek={onCardPeek}
          {variant}
          parentTitle={ticket.parent ? (rowById.get(ticket.parent)?.title ?? null) : null}
          onOpenParent={openParent}
          onShowChildren={() => showChildren(ticket.id)}
          onSetParent={() => setParentFor(ticket)}
          onNewChild={() => openComposer("todo", ticket.id)}
        />
      {/snippet}

    {#snippet columnView(col: Column, droppable: boolean, creatable: boolean)}
      {#if creatable && collapsedLanes[col.status]}
        <!-- TCK-0110: a folded open lane — the Closed rail's anatomy, and
             still this status's drop target. -->
        <button
          type="button"
          class="lane-rail"
          class:drop-target={drag?.over === col.status}
          class:armed={drag !== null}
          data-testid="lane-rail"
          data-status={col.status}
          data-drop={col.status}
          aria-expanded="false"
          title={`Show ${col.status} — or drop a card here to move it to ${col.status}`}
          onclick={() => toggleLane(col.status)}
        >
          <span class="hdot" style={`background:${statusColor(col.status)}`} aria-hidden="true"></span>
          <span class="rail-label">{col.status} ({col.tickets.length})</span>
          <span class="chev" aria-hidden="true">▸</span>
        </button>
      {:else}
        <!-- TCK-0098 / TCK-0109: lanes cap at ~420px (wide screens no longer stretch
             them) and an EMPTY lane shrinks to a narrow drop lane — still a
             full-height data-drop target, its hint arming while a drag is
             live. -->
        <section
          class="column"
          class:empty={col.tickets.length === 0}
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
            {#if creatable}
              <!-- TCK-0098: create straight into this lane (the composer
                   opens preset to the status + the active theme filter). -->
              <button
                type="button"
                class="tk-btn tk-btn-ghost tk-btn-sm col-new"
                data-testid="column-new"
                aria-label={`New ticket in ${col.status}`}
                title={`New ticket in ${col.status}`}
                onclick={() => openComposer(col.status)}
              >
                +
              </button>
              <button
                type="button"
                class="tk-btn tk-btn-ghost tk-btn-sm col-fold"
                data-testid="lane-collapse"
                aria-expanded="true"
                aria-label={`Collapse ${col.status}`}
                title={`Collapse ${col.status}`}
                onclick={() => toggleLane(col.status)}
              >
                ◂
              </button>
            {/if}
          </h2>
          <div class="body">
              {#if col.tickets.length === 0}
              <p class="drop-hint" class:armed={drag !== null && droppable} data-testid="column-empty">
                {drag !== null && droppable ? "Drop here" : "Empty"}
              </p>
            {:else if col.groups}
              <!-- TCK-0059: grouped body — sections under small headers
                   (non-empty only; the model never emits empty groups).
                   Headers carry NO data-drop: the hit target for a drag is
                   still the status-keyed column around them. TCK-0098: the
                   cards drop their theme chip here — the header names it. -->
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
                      <span class="gname">No theme</span>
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
      {/if}
    {/snippet}

    {#snippet truncationView(cut: Truncation, offerMore: boolean)}
      <p class="truncated" data-testid="closed-truncation">
        Showing {cut.shown} of {cut.total} closed
        {#if offerMore}
          — <button
            type="button"
            class="show-more"
            data-testid="closed-show-more"
            disabled={cut.pending}
            onclick={showMore}
          >
            {cut.pending ? "loading…" : `show ${cut.more} more`}
          </button>
        {/if}
      </p>
    {/snippet}

    {#if composer}
      <!-- TCK-0098: a popover over the board (fixed — no layout shift);
           re-keyed per open so a different column's "+" re-seeds it. -->
      {#key composer}
        <NewTicketComposer
          code={projectCode}
          initialStatus={composer.status}
          initialTheme={filters.theme}
          initialParent={composer.parent ?? filters.parent ?? null}
          onCreated={onCreated}
          onCancel={() => (composer = null)}
        />
      {/key}
    {/if}

    <!-- TCK-0098: ONE compact toolbar row — find · theme · release ·
         group, then the active-filter count + Clear. The labels moved
         into the controls (aria-labels + "All themes"-style defaults), so
         the bar no longer wraps onto a second row of captions. -->
    <div class="filters" role="group" aria-label="Board filters" data-testid="board-filters">
      <!-- TCK-0054: human placeholder; the kbd / hint (the shortcut is
           real — onBoardKeydown) yields as soon as there's text. The 3+
           chars server-side rule lives in the tooltip. -->
      <span class="findwrap">
        <input
          data-testid="filter-text"
          type="search"
          aria-label="Find"
          placeholder="Filter titles or IDs…"
          title="Title text, or a ticket number (91, #0091, TCK-009) — 3+ chars goes server-side"
          class:active={filters.q.length > 0}
          value={filters.q}
          oninput={(event) => setFilter("q", event.currentTarget.value)}
        />
        {#if filters.q.length === 0}<kbd class="findhint">/</kbd>{/if}
      </span>
      <select
        data-testid="filter-theme"
        aria-label="Theme"
        class:active={filters.theme !== null}
        value={filters.theme ?? ""}
        onchange={(event) => setFilter("theme", event.currentTarget.value || null)}
      >
        <option value="">All themes</option>
        {#each themes.data ?? [] as theme (theme.slug)}
          <option value={theme.slug}>{theme.slug}</option>
        {/each}
      </select>
      <select
        data-testid="filter-release"
        aria-label="Release"
        class:active={filters.release !== null}
        value={filters.release === null ? "" : String(filters.release)}
        onchange={(event) =>
          setFilter(
            "release",
            event.currentTarget.value === "" ? null : Number(event.currentTarget.value),
          )}
      >
        <option value="">All releases</option>
        {#each releases as release (release)}
          <!-- TCK-0054: numeric wire value, R-prefixed display label. -->
          <option value={String(release)}>{`R${release}`}</option>
        {/each}
      </select>
      <!-- TCK-0059: the in-column grouping lens — none/theme (the release
           option went with the version-sort features, TCK-0080). A view
           lens: setFilter rides the URL sync, the model consumes it, the
           fetches never do. Per-session (no localStorage): absence IS
           the default. -->
      <select
        data-testid="group-select"
        aria-label="Group"
        value={filters.group}
        onchange={(event) => setFilter("group", event.currentTarget.value as GroupMode)}
      >
        <option value="none">No grouping</option>
        <option value="theme">Group by theme</option>
      </select>
      <!-- TCK-0112: Board | List — the same filters, data and keys. -->
      <span class="viewswitch" role="group" aria-label="View">
        <button
          type="button"
          class="tk-btn tk-btn-ghost tk-btn-sm"
          data-testid="view-board"
          aria-pressed={view === "board"}
          onclick={() => setView("board")}
        >Board</button>
        <button
          type="button"
          class="tk-btn tk-btn-ghost tk-btn-sm"
          data-testid="view-list"
          aria-pressed={view === "list"}
          onclick={() => setView("list")}
        >List</button>
      </span>
      {#if filters.parent}
        <!-- TCK-0116: the parent filter has no dropdown — it is entered
             from a parent's "Show children" and shows as this chip. -->
        <span class="parent-filter" data-testid="filter-parent">
          <span title={rowById.get(filters.parent)?.title ?? filters.parent}>Children of {filters.parent}</span>
          <button
            type="button"
            data-testid="filter-parent-clear"
            aria-label={`Remove the children-of-${filters.parent} filter`}
            title="Remove this filter"
            onclick={() => setFilter("parent", null)}
          >×</button>
        </span>
      {/if}
      {#if filterCount > 0}
        <span class="filter-count" data-testid="filter-count">
          {filterCount} {filterCount === 1 ? "filter" : "filters"}
        </span>
        <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" data-testid="filter-clear" onclick={clearFilters}>
          Clear
        </button>
      {/if}
    </div>

    {#if !openQuery?.data && !closedQuery?.data}
      <!-- G5 (TCK-0036): bones first, words for AT/tests. -->
      <div class="loading" data-testid="board-loading" role="status">
        <p class="sr">Loading…</p>
        <div class="columns">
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
        <p class="headline">No tickets yet — create the first one</p>
        <button type="button" class="tk-btn tk-btn-primary" data-testid="board-empty-create" onclick={() => openComposer()}>
          + New ticket
        </button>
        <p class="dim">From the CLI: <code>ticket task new "…"</code></p>
      </div>
    {:else if boardEmpty}
      <!-- B3: filters active — say what is active, offer the way out. -->
      <div class="empty-state" data-testid="board-empty">
        <p class="headline" data-testid="board-empty-text">
          No tickets match
          {#if filters.theme}theme “{filters.theme}”{/if}
          {#if filters.release}release {`R${filters.release}`}{/if}
          {#if filters.q}“{filters.q}”{/if}
          {#if filters.parent}children of {filters.parent}{/if}
        </p>
        <button type="button" class="tk-btn tk-btn-secondary" data-testid="filter-clear" onclick={clearFilters}>Clear filters</button>
      </div>
    {:else}
      <div class="workspace" class:listing={view === "list"}>
        {#if view === "list"}
          <!-- TCK-0112: the list — status sections of one-line rows; the
               peek opens beside it (split view on wide screens). -->
          <div class="list" data-testid="board-list">
            {#each listSections as col (col.status)}
              {@const folded = listFolded(col.status)}
              <section class="lgroup" data-testid="list-group" data-status={col.status}>
                <div class="lhead">
                  <button
                    type="button"
                    class="lfold"
                    data-testid="list-group-head"
                    aria-expanded={!folded}
                    onclick={() => toggleListFold(col.status)}
                  >
                    <span class="chev" aria-hidden="true">{folded ? "▸" : "▾"}</span>
                    <span class="hdot" style={`background:${statusColor(col.status)}`} aria-hidden="true"></span>
                    {col.status} <span class="count">{col.tickets.length}</span>
                  </button>
                  {#if OPEN_STATUSES.includes(col.status)}
                    <button
                      type="button"
                      class="tk-btn tk-btn-ghost tk-btn-sm col-new"
                      data-testid="column-new"
                      aria-label={`New ticket in ${col.status}`}
                      title={`New ticket in ${col.status}`}
                      onclick={() => openComposer(col.status)}
                    >+</button>
                  {/if}
                </div>
                {#if !folded}
                  {#if col.tickets.length === 0}
                    <p class="lempty" data-testid="list-empty">No tickets</p>
                  {:else if col.groups}
                    {#each col.groups as group (group.key)}
                      <p class="lsub" data-group={group.key}>
                        {group.key === "" ? "No theme" : (themeRows.get(group.key)?.name ?? group.key)}
                        <span class="count">{group.tickets.length}</span>
                      </p>
                      {#each group.tickets as ticket (ticket.id)}
                        {@render card(ticket, "row")}
                      {/each}
                    {/each}
                  {:else}
                    {#each col.tickets as ticket (ticket.id)}
                      {@render card(ticket, "row")}
                    {/each}
                  {/if}
                {/if}
              </section>
            {/each}
          </div>
        {:else}
          <div class="columns" data-testid="board-columns">
            {#each model.open as col (col.status)}
              {@render columnView(col, true, true)}
            {/each}
            {#if model.other}
              {@render columnView(model.other, false, false)}
            {/if}
            <!-- TCK-0098: done/canceled live on the RIGHT of the open lanes
                 (no more below-the-fold section): a narrow Closed rail,
                 collapsed by default (localStorage per project, as before),
                 expands into the two closed columns beside it. Collapsed,
                 the rail is itself a drop target — a drop closes the card
                 as done. display:contents: rail and columns are lanes of
                 the one row. -->
            <div class="closed" data-testid="closed-group">
              <button
                type="button"
                class="closed-rail"
                class:drop-target={!closedExpanded && drag?.over === "done"}
                class:armed={!closedExpanded && drag !== null}
                data-testid="closed-toggle"
                data-drop={closedExpanded ? undefined : "done"}
                aria-expanded={closedExpanded}
                title={closedExpanded ? "Collapse the closed columns" : "Show done and canceled — or drop a card here to mark it done"}
                onclick={toggleClosed}
              >
                <span class="rail-label">Closed ({model.closedCount})</span>
                <span class="chev" aria-hidden="true">{closedExpanded ? "◂" : "▸"}</span>
              </button>
              {#if closedExpanded}
                {#each model.closed as col (col.status)}
                  {@render columnView(col, true, false)}
                {/each}
              {/if}
            </div>
          </div>
        {/if}
        {#if closedTruncation}
          <div class="footnotes">
            <!-- TCK-0092: the window holds the NEWEST closes (server
                 order); "show more" reaches further back — only while
                 expanded, the collapsed rail states the cut alone. -->
            {@render truncationView(
              closedTruncation,
              view === "list" ? !listFolded("done") || !listFolded("canceled") : closedExpanded,
            )}
          </div>
        {/if}
      </div>
    {/if}

    {#if conflict}
      <div class="conflict" data-testid="board-conflict">
        <p class="note">Move committed — sync conflicts remain:</p>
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
        <label class="tk-field-label">
          Status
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
        <label class="tk-field-label">
          Theme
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
            <option value="__clear__">No theme</option>
            {#each themes.data ?? [] as theme (theme.slug)}
              <option value={theme.slug}>{theme.slug}</option>
            {/each}
          </select>
        </label>
        <label class="tk-field-label">
          Release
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
            <option value="__clear__">No release</option>
            {#each releases as release (release)}
              <option value={String(release)}>{`R${release}`}</option>
            {/each}
          </select>
        </label>
        <button type="button" class="tk-btn tk-btn-secondary" data-testid="bulk-clear" disabled={bulkRunning} onclick={clearSelection}>
          Clear
        </button>
      </div>
    {/if}
  {/if}

  <div class="toasts" aria-live="polite">
    {#each toasts as entry (entry.id)}
      <!-- TCK-0116: up to two actions (Undo + the parent-hint fix); an
           action dismisses its toast. -->
      <p class="toast" data-testid="board-toast">
        <span class="toast-text">{entry.text}</span>
        {#each entry.actions as action (action.label)}
          <button
            type="button"
            data-testid={action.testid}
            onclick={() => {
              if (action.testid === "toast-fix") dismissToast(entry.id);
              action.run();
            }}
          >{action.label}</button>
        {/each}
      </p>
    {/each}
  </div>

  {#if peekId !== null}
    <!-- TCK-0111: the peek drawer — floating over the board (no backdrop:
         the board stays live under it, the cursor keeps driving it). -->
    <aside class="peek" data-testid="peek" aria-label={`Peek ${peekId}`}>
      <div class="peek-bar">
        <a
          class="tk-btn tk-btn-ghost tk-btn-sm"
          href={`/${projectCode}/t/${encodeURIComponent(peekId)}`}
          data-testid="peek-full"
          onclick={(event) => {
            if (!isPlainClick(event)) return;
            event.preventDefault();
            if (peekId) router.go(`/${projectCode}/t/${encodeURIComponent(peekId)}`);
          }}
        >Open full page ↗</a>
        <button
          type="button"
          class="tk-btn tk-btn-ghost tk-btn-sm"
          data-testid="peek-close"
          aria-label="Close peek"
          title="Close (Esc)"
          onclick={closePeek}
        >✕</button>
      </div>
      {#key peekId}
        <Detail code={projectCode} id={peekId} {feed} embedded />
      {/key}
    </aside>
  {/if}
</section>

<style>
  /* TCK-0101: type from .tk-page-title (tokens.css); spacing is local. */
  h1 {
    margin: 0 0 var(--tk-space-4);
  }
  h2 {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
    margin: 0 0 var(--tk-space-2);
    /* TCK-0101: no text-transform — a column header IS the status name
       (data), shown as stored, never re-cased. */
  }
  .hdot {
    border-radius: 50%;
    flex: none;
    height: 8px;
    width: 8px;
  }
  /* TCK-0111: the peek drawer — a fixed right-hand panel over the
     board; full screen on phones. */
  .peek {
    background: var(--tk-bg);
    border-left: 1px solid var(--tk-border);
    bottom: 0;
    box-shadow: -8px 0 24px rgb(0 0 0 / 0.12);
    box-sizing: border-box;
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
  @media (max-width: 48rem) {
    .peek {
      padding: 0 var(--tk-space-4) var(--tk-space-4);
      width: 100vw;
    }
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
  /* TCK-0112: the list view — status sections of one-line rows,
     scrolling inside the workspace like the lanes do. */
  .list {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .lhead {
    align-items: center;
    background: color-mix(in srgb, var(--tk-text) 4%, var(--tk-surface));
    border-bottom: 1px solid var(--tk-border);
    display: flex;
    padding-right: var(--tk-space-2);
    position: sticky;
    top: 0;
    z-index: 1;
  }
  .lfold {
    align-items: center;
    background: none;
    border: none;
    color: var(--tk-text);
    cursor: pointer;
    display: flex;
    flex: 1;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    font-weight: 600;
    gap: var(--tk-space-2);
    padding: var(--tk-space-2) var(--tk-space-3);
    text-align: left;
  }
  .lfold .chev {
    color: var(--tk-text-muted);
    width: 0.75rem;
  }
  .lfold .count,
  .lsub .count {
    color: var(--tk-text-muted);
    font-weight: 400;
  }
  .lempty,
  .lsub {
    border-bottom: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    padding: var(--tk-space-2) var(--tk-space-3) var(--tk-space-2) 2.25rem;
  }
  .lsub {
    font-size: var(--tk-font-size-xs);
  }
  .viewswitch {
    display: inline-flex;
    gap: 2px;
    margin-left: auto;
  }
  .viewswitch [aria-pressed="true"] {
    background: var(--tk-surface);
    box-shadow: inset 0 0 0 1px var(--tk-border);
    color: var(--tk-text);
  }
  /* Split view: on wide screens the list yields the peek's width instead
     of sliding under it (the drawer is fixed to the viewport's right). */
  @media (min-width: 64rem) {
    .board.split {
      padding-right: calc(min(44rem, 92vw) - var(--tk-space-4));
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
    /* TCK-0112: the list never scrolls sideways — no fade. */
    .workspace.listing::after {
      content: none;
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
  /* TCK-0098: one toolbar row (it wraps only when the viewport truly
     can't hold it — phones). A control narrowing the board wears the
     accent border, so the active filters read at a glance. */
  .filters {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
    margin-bottom: var(--tk-space-3);
  }
  .filters select,
  .filters input {
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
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
  /* B2 → TCK-0098: one flex row of lanes. A lane with cards grows to
     share the width but CAPS at 420px (TCK-0109: 320 left a wide band
     empty with Closed collapsed; uncapped cards read worse); an empty lane shrinks
     to a narrow drop lane. Lanes fill the workspace height and their
     bodies scroll inside it. */
  .columns {
    align-items: stretch;
    display: flex;
    flex: 1;
    gap: var(--tk-space-3);
    min-height: 0;
    overflow-x: auto;
    padding-bottom: var(--tk-space-3);
  }
  .column {
    background: color-mix(in srgb, var(--tk-surface) 65%, transparent);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    box-sizing: border-box;
    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    gap: var(--tk-space-2);
    max-height: 100%;
    max-width: 420px;
    min-width: 230px;
    padding: var(--tk-space-3);
  }
  .column.empty {
    flex: 0 0 9.5rem;
    min-width: 0;
  }
  .column.drop-target {
    border-color: var(--tk-accent);
    box-shadow: 0 0 0 1px var(--tk-accent) inset;
  }
  .column .body {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--tk-space-2);
    min-height: var(--tk-space-5);
    overflow-y: auto;
  }
  /* The empty lane's body: a quiet dashed well, armed (accent) while a
     drag is live so the lane reads as a place to drop. */
  .drop-hint {
    align-items: center;
    border: 1px dashed var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    display: flex;
    flex: 1;
    font-size: var(--tk-font-size-sm);
    justify-content: center;
    margin: 0;
    min-height: 4rem;
  }
  .drop-hint.armed {
    border-color: var(--tk-accent);
    color: var(--tk-accent);
  }
  .col-new {
    margin-left: auto;
  }
  /* TCK-0098: the Closed group's lanes join the row (display:contents);
     the rail is a narrow full-height lane with vertical text. */
  .closed {
    display: contents;
  }
  .closed-rail {
    align-items: center;
    background: none;
    border: 1px dashed var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    display: flex;
    flex: 0 0 2.25rem;
    flex-direction: column;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    padding: var(--tk-space-3) 0;
  }
  /* TCK-0110: a folded open lane wears the same rail (solid border —
     it is a live lane, not the collapsed archive). */
  .lane-rail {
    align-items: center;
    background: color-mix(in srgb, var(--tk-surface) 65%, transparent);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    display: flex;
    flex: 0 0 2.25rem;
    flex-direction: column;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    font-weight: 600;
    gap: var(--tk-space-2);
    padding: var(--tk-space-3) 0;
  }
  .lane-rail:hover,
  .lane-rail.armed {
    border-color: var(--tk-accent);
    color: var(--tk-text);
  }
  .lane-rail.drop-target {
    box-shadow: 0 0 0 1px var(--tk-accent) inset;
    color: var(--tk-accent);
  }
  .col-fold {
    color: var(--tk-text-muted);
  }
  .closed-rail:hover {
    border-color: var(--tk-accent);
    color: var(--tk-text);
  }
  .closed-rail.armed {
    border-color: var(--tk-accent);
  }
  .closed-rail.drop-target {
    border-style: solid;
    box-shadow: 0 0 0 1px var(--tk-accent) inset;
    color: var(--tk-accent);
  }
  .rail-label {
    white-space: nowrap;
    writing-mode: vertical-rl;
  }
  .footnotes {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-4);
  }
  /* Phones (the TCK-0078/0090 breakpoint): one swipeable lane at a time,
     ~80% of the viewport so the next lane peeks in; empty lanes stay
     narrow. */
  @media (max-width: 48rem) {
    .column {
      flex: 0 0 min(80vw, 300px);
      max-width: none;
      min-width: 0;
    }
    /* The toolbar folds to two rows on a phone: find on its own, the
       three selects sharing the next. */
    .findwrap {
      flex: 1 1 100%;
    }
    .findwrap input {
      box-sizing: border-box;
      width: 100%;
    }
    .filters select {
      flex: 1 1 0;
      min-width: 0;
    }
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
    margin: 0 auto;
    padding: var(--tk-space-1) var(--tk-space-3);
  }
  .truncated {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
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
    display: flex;
    gap: var(--tk-space-1);
  }
  .bulkbar select {
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-select-pad-end) var(--tk-space-1) var(--tk-space-2);
  }
  /* TCK-0101: Clear is a .tk-btn-secondary — height-matched to the
     selects beside it. */
  .bulkbar button {
    padding: var(--tk-space-1) var(--tk-space-3);
  }
  .bulkbar select:disabled {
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
  .toast {
    flex-wrap: wrap;
  }
  .toast-text {
    flex: 1 1 12rem;
    white-space: pre-line;
  }
  .toast button {
    white-space: nowrap;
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
