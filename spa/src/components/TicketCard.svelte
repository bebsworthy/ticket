<script lang="ts">
  // TicketCard — one board card (TCK-0024): `ID · 2-line truncated title ·
  // theme chip · open-question badge · blocked indicator`, a kebab menu
  // (the keyboard/AT move path), and the pointer-DnD plumbing. The card
  // itself is not keyboard-focusable BY DESIGN: the menu button one Tab
  // stop away exposes Move to… / Open / Copy ID, which is the whole card
  // surface (the spec's a11y fallback).
  //
  // Badges ride a per-card `task show` fetch cached under
  // `/api/badges/<id>` (the feed's invalidation map updates those on
  // question/link events — see events/feed.svelte.ts). Cards only mount
  // when their group is visible (the Closed group renders collapsed), so
  // collapsed columns cost no fetches.
  import { untrack } from "svelte";
  import { taskShow } from "../api/tasks.ts";
  import { useQuery, projectKey } from "../state/queries.svelte.ts";
  import type { TaskShowData, Ticket } from "../api/types.ts";
  import { isDragPointer, type DragGrab } from "../lib/boardModel.ts";
  import { ageOf } from "../lib/questions.ts";
  import { priorityColor } from "../lib/priority.ts";
  import { router } from "../lib/router.svelte.ts";
  import { statusColor } from "../lib/statusColor.ts";
  import ThemeChip from "./ThemeChip.svelte";
  import CardMenu from "./CardMenu.svelte";

  let {
    ticket,
    code,
    themeName = null,
    themeColor = null,
    selected = false,
    picked = false,
    onDragStart,
    onDragMove,
    onDragEnd,
    onMove,
    onCopyId,
    onCardSelect,
  }: {
    ticket: Ticket;
    /** The board's project code — the badge query is project-scoped
     * (GATE-3 hardening: keyed by code, never a foreign project's row). */
    code: string;
    /** The theme row's display fields (Board's registry lookup); the chip
     * labels with the NAME so renames show immediately (SSE refetch),
     * falling back to the slug when the registry has not loaded. */
    themeName?: string | null;
    themeColor?: string | null;
    /** The keyboard cursor (j/k) rests here — a pure visual ring. */
    selected?: boolean;
    /** TCK-0058: membership in the board's bulk-selection set — a tinted
     * fill distinct from the cursor's ring (both can stack on one card). */
    picked?: boolean;
    /** Pointer DnD (Board-owned): threshold-crossing start, then moves. */
    onDragStart: (ticket: Ticket, element: HTMLElement, grab: DragGrab) => void;
    onDragMove: (x: number, y: number) => void;
    onDragEnd: (cancelled: boolean) => void;
    /** Menu "Move to…" — the keyboard path for status changes. */
    onMove: (status: string) => void;
    /** Menu "Copy ID" — Board owns the clipboard + toast. */
    onCopyId: (ticket: Ticket) => void;
    /** TCK-0058: modifier-click selection — when present, shift/ctrl/⌘
     * clicks select (Board owns the set semantics) and NEVER open the
     * card; plain clicks still fall through to open. */
    onCardSelect?: (ticket: Ticket, event: MouseEvent) => void;
  } = $props();

  // The badge key captures the id and project ONCE (cards are keyed by
  // id — a same-instance id change is not a supported transition);
  // `untrack` makes the init-time capture explicit (same pattern as
  // Detail.svelte).
  const ticketId = untrack(() => ticket.id);
  const projectCode = untrack(() => code);

  const details = useQuery<TaskShowData>(
    projectKey(projectCode, `/api/badges/${ticketId}`),
    () => taskShow(ticketId),
  );

  $effect(() => {
    details.mounted = true;
    return () => {
      details.mounted = false;
    };
  });

  let openQuestions = $derived(details.data?.open_questions ?? 0);
  let blocked = $derived((details.data?.links?.blocked_by.length ?? 0) > 0);

  let root: HTMLElement | undefined;
  let press: (DragGrab & { active: boolean }) | null = null;
  let suppressClick = false;

  const DRAG_THRESHOLD_PX = 5;

  function open(): void {
    router.go(`/${ticket.id.split("-")[0]}/t/${encodeURIComponent(ticket.id)}`);
  }

  // --- pointer DnD -----------------------------------------------------------------
  // Window-level listeners (added on press, removed on release): events
  // bubble to window with or without pointer capture, so one shape covers
  // browsers and jsdom. A press that never crosses the threshold is a
  // click, not a drag.

  function onPointerDown(event: PointerEvent): void {
    // TCK-0078 (q-000015): DnD is a mouse affordance — touch/pen pointers
    // never arm the drag listeners, so a finger scroll or lane swipe over a
    // card is handed straight to the browser (the ghost can never fight a
    // scroll gesture). The kebab menu is the touch move path.
    if (!isDragPointer(event.pointerType)) return;
    if (event.button !== 0) return;
    if ((event.target as Element).closest("[data-no-drag]")) return;
    if (!root) return;
    const rect = root.getBoundingClientRect();
    press = {
      x: event.clientX,
      y: event.clientY,
      offX: event.clientX - rect.left,
      offY: event.clientY - rect.top,
      width: rect.width,
      active: false,
    };
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerCancel);
  }

  function onPointerMove(event: PointerEvent): void {
    if (!press || !root) return;
    if (!press.active) {
      if (Math.hypot(event.clientX - press.x, event.clientY - press.y) < DRAG_THRESHOLD_PX) return;
      press.active = true;
      suppressClick = true;
      onDragStart(ticket, root, press);
    }
    onDragMove(event.clientX, event.clientY);
  }

  function release(): void {
    window.removeEventListener("pointermove", onPointerMove);
    window.removeEventListener("pointerup", onPointerUp);
    window.removeEventListener("pointercancel", onPointerCancel);
  }

  function onPointerUp(): void {
    release();
    if (press?.active) onDragEnd(false);
    press = null;
  }

  function onPointerCancel(): void {
    release();
    if (press?.active) onDragEnd(true);
    press = null;
  }

  function onCardClick(event: MouseEvent): void {
    if (suppressClick) {
      // The pointerup that ended a drag is followed by a click — swallow
      // it so dropping a card never navigates to the detail route.
      event.preventDefault();
      suppressClick = false;
      return;
    }
    if ((event.target as Element).closest("[data-menu-root]")) return;
    // TCK-0058: modifier-clicks select (Board owns the set semantics);
    // they must never open the card. Plain clicks stay the open path.
    if (onCardSelect && (event.shiftKey || event.ctrlKey || event.metaKey)) {
      onCardSelect(ticket, event);
      return;
    }
    open();
  }

  // Imperative wiring (an action, not template handlers): the card root
  // is a static container BY DESIGN — its keyboard surface is the Open
  // button and the kebab menu, and the a11y lint agrees with that split.
  function cardInteractions(node: HTMLElement): { destroy: () => void } {
    root = node;
    node.addEventListener("pointerdown", onPointerDown);
    node.addEventListener("click", onCardClick);
    return {
      destroy() {
        node.removeEventListener("pointerdown", onPointerDown);
        node.removeEventListener("click", onCardClick);
      },
    };
  }
</script>

<div
  class="card"
  class:selected
  class:picked
  data-testid="ticket-card"
  data-id={ticket.id}
  use:cardInteractions
>
  <button class="open" type="button" data-testid="card-open">
    <span class="head">
      <!-- B1 (TCK-0035): the card's status travels WITH it — the six
           semantic tokens on one dot, so a card is readable even when its
           column (or the viewport) is off-screen. -->
      <span class="dot" style={`background:${statusColor(ticket.status)}`} aria-hidden="true"></span>
      <span class="id">{ticket.id}</span>
      {#if ticket.theme}
        <ThemeChip slug={ticket.theme} label={themeName ?? undefined} color={themeColor} />
      {/if}
      <!-- TCK-0041: a set priority rides the head as a word chip in its
           token color; `none` renders nothing (most tickets are
           unprioritized — the marker must be earned). TCK-0050: the native
           `title` names the level on hover (house tooltip style — the
           visible word is the accessible name). -->
      {#if ticket.priority && ticket.priority !== "none"}
        <span
          class="priority"
          data-testid="priority-chip"
          title="priority: {ticket.priority}"
          style={`--pc:${priorityColor(ticket.priority)}`}
        >{ticket.priority}</span>
      {/if}
    </span>
    <span class="title" data-testid="card-title">{ticket.title}</span>
    <span class="badges">
      <!-- TCK-0059: the card's age — the questions inbox's m/h/d rule
           (date-only past a week). Always renders (every ticket has a
           birthday), plain muted text rather than a chip, with the
           absolute timestamp on the title tooltip (house rule). -->
      <span class="age" data-testid="card-age" title={ticket.created_at}>{ageOf(ticket.created_at)}</span>
      {#if openQuestions > 0}
        <span
          class="badge questions"
          data-testid="open-questions-badge"
          title="{openQuestions} open question{openQuestions === 1 ? '' : 's'} — answer in the questions inbox"
        >
          {openQuestions}Q
        </span>
      {/if}
      {#if blocked}
        <span class="badge blocked" data-testid="blocked-indicator" title="blocked by another ticket">
          ⛓ blocked
        </span>
      {/if}
    </span>
  </button>
  <CardMenu currentStatus={ticket.status} onMove={onMove} onOpen={open} onCopyId={() => onCopyId(ticket)} />
</div>

<style>
  .card {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: grab;
    display: flex;
    /* relative is vestigial (CardMenu's popover anchors to its own .wrap),
       but it documents the TCK-0039 trap: this scoped rule out-specifies
       Board's unscoped .drag-ghost class, so the ghost's fixed positioning
       is applied INLINE by Board — never rely on the class cascade here. */
    position: relative;
    /* TCK-0078: touch gestures scroll the board — cards no longer claim
       them (DnD arms only for mouse pointers; see onPointerDown). */
    user-select: none;
    width: 100%;
  }
  .card:hover {
    border-color: var(--tk-accent);
  }
  .card.selected {
    border-color: var(--tk-accent);
    box-shadow: inset 0 0 0 1px var(--tk-accent);
  }
  /* TCK-0058: bulk-set membership — a tinted fill, NOT the cursor's ring,
     so a picked card under the cursor shows both marks at once. */
  .card.picked {
    background: color-mix(in srgb, var(--tk-accent) 8%, var(--tk-surface));
    border-color: color-mix(in srgb, var(--tk-accent) 45%, var(--tk-border));
  }
  .open {
    background: none;
    border: none;
    cursor: pointer;
    display: flex;
    flex: 1;
    flex-direction: column;
    font: inherit;
    gap: var(--tk-space-2);
    min-width: 0;
    padding: var(--tk-space-3);
    text-align: left;
  }
  .head {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
  }
  .head .dot {
    border-radius: 50%;
    flex: none;
    height: 8px;
    width: 8px;
  }
  .id {
    font-family: var(--tk-font-mono);
  }
  .priority {
    border: 1px solid var(--pc);
    border-radius: 999px;
    color: var(--pc);
    flex: none;
    font-size: var(--tk-font-size-xs);
    line-height: 1;
    padding: 2px 6px;
    text-transform: lowercase;
  }
  .title {
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    color: var(--tk-text);
    display: -webkit-box;
    font-size: var(--tk-font-size);
    overflow: hidden;
  }
  .badges {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
  }
  .age {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    line-height: 1;
    white-space: nowrap;
  }
  .badge.questions {
    background: color-mix(in srgb, var(--tk-status-doing) 10%, transparent);
    border: 1px solid color-mix(in srgb, var(--tk-status-doing) 45%, transparent);
    border-radius: 999px;
    color: var(--tk-status-doing);
    line-height: 1;
    padding: 2px 7px;
    white-space: nowrap;
  }
  .badge.blocked {
    background: color-mix(in srgb, var(--tk-danger) 8%, transparent);
    border: 1px solid color-mix(in srgb, var(--tk-danger) 40%, transparent);
    border-radius: 999px;
    color: var(--tk-danger);
    line-height: 1;
    padding: 2px 7px;
    white-space: nowrap;
  }
</style>
