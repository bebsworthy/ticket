<script lang="ts">
  // TicketCard — one board card (TCK-0024): `ID · 2-line truncated title ·
  // theme chip · open-question badge · blocked indicator`, a kebab menu
  // (the keyboard/AT move path), and the pointer-DnD plumbing. The card
  // itself is not keyboard-focusable BY DESIGN: the menu button one Tab
  // stop away exposes Move to… / Open / Copy ID, which is the whole card
  // surface (the spec's a11y fallback).
  //
  // TCK-0098: the card's open surface is a real LINK now (`<a href>` to
  // the detail route) — hover shows the URL, ⌘/ctrl-click and
  // middle-click open a new tab natively, and only a plain primary click
  // is intercepted into the router (isPlainClick). Selection gestures
  // (shift = range, alt/⌥ = toggle — ⌘/ctrl belong to the browser now)
  // and the post-drag click are swallowed before the browser sees them.
  // The anchor is draggable=false so the browser's own link drag never
  // races the pointer DnD. Anatomy: the head row is status dot + id
  // (nowrap — it never breaks across lines); the theme chip moved to the
  // footer beside the badges (hidden while the board groups by theme —
  // the group header already says it), and the age reads as a compact
  // relative age with the absolute stamps in its tooltip. TCK-0108: that
  // age is TIME IN STATUS — since `status_changed_at` (how long a todo
  // has waited, how long ago a done card closed), not since creation.
  //
  // Badges render from the ROW (TCK-0097): every `GET /api/tasks` row
  // carries `open_questions` + the blocker counts, so a board load is two
  // list fetches regardless of card count — no per-card `task show` (the
  // old `/api/badges/<id>` queries were an N+1). Freshness rides the
  // lists: the feed's invalidation map refetches them on question/link/
  // task events (events/feed.svelte.ts).
  //
  // TCK-0116 (parent tickets), also from the row: a child shows a parent
  // chip on its id row (`↑ PARENT-ID`, the parent's title in the tooltip;
  // a plain click opens the parent the way the card itself opens — peek
  // on the board); a parent shows a progress line under the title (a thin
  // bar + `k/n` closed children — a click filters the board to them) and,
  // while its status differs from the children's suggestion, a lasting
  // `→ S` mismatch badge (it covers CLI moves and hand edits, which never
  // toast). The chip and the progress line live INSIDE the card link, so
  // they are pointer shortcuts only; the kebab menu's Open parent / Show
  // children are their keyboard/AT path (the TCK-0024 split).
  //
  // TCK-p3gf: what holds a card back comes from the server's readiness
  // reasons (SPEC §4.4) on the row: `⛓ blocked` names every open blocker,
  // the ones it has through its parent included, and a blocking question
  // shows whose answer the card waits for.
  //
  // TCK-ma7j: a todo card without a spec says so (`no spec`).
  //
  // TCK-6whs: a doing card says since when its holder has it, until when a
  // lease runs, and once that is over how long ago.
  import type { BadgeCounts, ParentCounts, Readiness, Ticket } from "../api/types.ts";
  import { lacksSpec } from "../lib/advice.ts";
  import { childProgress, isMismatch } from "../lib/parents.ts";
  import { blockedText, blockersOf, blockingQuestionsOf, questionsText, waitingOn } from "../lib/readiness.ts";
  import { isDragPointer, type DragGrab } from "../lib/boardModel.ts";
  import { absoluteStamp, compactAge } from "../lib/questions.ts";
  import { actorText } from "../lib/actor.ts";
  import { holdOf } from "../lib/lease.ts";
  import { currentTime } from "../state/now.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { statusColor } from "../lib/statusColor.ts";
  import ThemeChip from "./ThemeChip.svelte";
  import CardMenu from "./CardMenu.svelte";

  let {
    ticket,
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
    showTheme = true,
    themes = [],
    onMoveTop,
    onMoveBottom,
    onSetTheme,
    onCopyBrief,
    onDelete,
    onPeek,
    variant = "card",
    dragging = false,
    dropEdge = null,
    parentTitle = null,
    onOpenParent,
    onShowChildren,
    onSetParent,
    onNewChild,
  }: {
    /** A list row; the badge counts are optional because a row merged
     * from a bare PATCH Ticket may briefly lack them (render: no badge). */
    ticket: Ticket & Partial<BadgeCounts> & ParentCounts & Readiness;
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
    /** TCK-0058 / TCK-0098: selection clicks — when present, shift- and
     * alt/⌥-clicks select (Board owns the set semantics) and NEVER open
     * the card; ⌘/ctrl-clicks are the browser's (new tab); plain clicks
     * open through the router. */
    onCardSelect?: (ticket: Ticket, event: MouseEvent) => void;
    /** TCK-0098: false while the board groups by theme (the group header
     * names it — a per-card chip would only repeat it). */
    showTheme?: boolean;
    /** TCK-0098: the card menu's extra verbs (see CardMenu). */
    themes?: { slug: string; name: string }[];
    onMoveTop?: () => void;
    onMoveBottom?: () => void;
    onSetTheme?: (slug: string | null) => void;
    onCopyBrief?: () => void;
    onDelete?: () => void;
    /** TCK-0111: when present, a plain click opens the board's peek
     * drawer instead of routing (the menu's "Open" still routes). */
    onPeek?: (ticket: Ticket) => void;
    /** TCK-0112: "row" = the list view's dense one-line anatomy (same
     * link, selection, peek, menu and drag semantics). */
    variant?: "card" | "row";
    /** TCK-veh6: this row is being dragged (a copy follows the pointer). */
    dragging?: boolean;
    /** TCK-veh6: the edge where the dragged row would land. */
    dropEdge?: "before" | "after" | null;
    /** TCK-0116: the parent's title for the chip's tooltip (Board's row
     * lookup — null when the parent is not on the board). */
    parentTitle?: string | null;
    /** TCK-0116: open the parent (chip click + menu). */
    onOpenParent?: (parentId: string) => void;
    /** TCK-0116: filter the board to this card's children. */
    onShowChildren?: () => void;
    /** TCK-0116: the menu's Set parent… / New child. */
    onSetParent?: () => void;
    onNewChild?: () => void;
  } = $props();

  let parentId = $derived(ticket.parent ?? null);
  let progress = $derived(childProgress(ticket));
  let mismatch = $derived(isMismatch(ticket));
  let progressTitle = $derived(
    progress
      ? `${progress.closed} of ${progress.total} child${progress.total === 1 ? "" : "ren"} closed` +
          (onShowChildren ? " — click to show them" : "")
      : "",
  );

  let href = $derived(`/${ticket.id.split("-")[0]}/t/${encodeURIComponent(ticket.id)}`);
  // TCK-0108: a row from before the server knew the stamp falls back to
  // creation — the pre-TCK-0108 card age — rather than rendering nothing.
  let statusSince = $derived(ticket.status_changed_at || ticket.created_at);
  let ageTitle = $derived(
    `${statusLabel(ticket.status)} since ${absoluteStamp(statusSince)} · created ` +
      `${absoluteStamp(ticket.created_at)} · updated ${absoluteStamp(ticket.modified_at)}`,
  );

  function statusLabel(status: string): string {
    return status.charAt(0).toUpperCase() + status.slice(1);
  }

  let openQuestions = $derived(ticket.open_questions ?? 0);
  let blocked = $derived(blockedText(blockersOf(ticket)));
  let blockingQuestions = $derived(blockingQuestionsOf(ticket));
  let waiting = $derived(waitingOn(blockingQuestions));

  let hold = $derived(holdOf(ticket, currentTime()));

  let root: HTMLElement | undefined;
  let press: (DragGrab & { active: boolean }) | null = null;
  let suppressClick = false;

  const DRAG_THRESHOLD_PX = 5;

  function open(): void {
    router.go(href);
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

  function finish(cancelled: boolean): void {
    release();
    if (press?.active) {
      onDragEnd(cancelled);
      // TCK-0098: the drop's click (if any) dispatches in this same task;
      // a drop that lands OFF the card never clicks it, nor does a cancel —
      // clear the flag after the task so it cannot swallow the next real
      // click.
      setTimeout(() => {
        suppressClick = false;
      }, 0);
    }
    press = null;
  }

  function onPointerUp(): void {
    finish(false);
  }

  function onPointerCancel(): void {
    finish(true);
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
    // TCK-0116: the parent chip / progress line are pointer shortcuts
    // inside the link — a plain click takes them instead of the card.
    if (isPlainClick(event)) {
      if (parentId && onOpenParent && (event.target as Element).closest("[data-parent-chip]")) {
        event.preventDefault();
        onOpenParent(parentId);
        return;
      }
      if (progress && onShowChildren && (event.target as Element).closest("[data-show-children]")) {
        event.preventDefault();
        onShowChildren();
        return;
      }
    }
    // TCK-0058: selection clicks select (Board owns the set semantics);
    // they must never open the card — preventDefault also stops the
    // link's native shift (new window) / alt (download) default.
    if (onCardSelect && (event.shiftKey || event.altKey)) {
      event.preventDefault();
      onCardSelect(ticket, event);
      return;
    }
    // TCK-0098: ⌘/ctrl (and anything else unplain) is the browser's —
    // the href opens a new tab natively. Plain clicks route in-app.
    if (!isPlainClick(event)) return;
    event.preventDefault();
    if (onPeek) onPeek(ticket);
    else open();
  }

  // Imperative wiring (an action, not template handlers): the card root
  // is a static container BY DESIGN — its keyboard surface is the open
  // link (TCK-0098) and the kebab menu; the a11y lint agrees with that split.
  function cardInteractions(node: HTMLElement): { destroy: () => void } {
    root = node;
    // TCK-0098: no native HTML drag of the link/text — pointer DnD owns
    // the gesture (a native dragstart would pointercancel it).
    const noNativeDrag = (event: DragEvent): void => event.preventDefault();
    node.addEventListener("pointerdown", onPointerDown);
    node.addEventListener("click", onCardClick);
    node.addEventListener("dragstart", noNativeDrag);
    return {
      destroy() {
        node.removeEventListener("pointerdown", onPointerDown);
        node.removeEventListener("click", onCardClick);
        node.removeEventListener("dragstart", noNativeDrag);
        // A live drag outlives its card (a refetch may render it in another
        // section); a press that has not become one goes with it.
        if (press && !press.active) {
          release();
          press = null;
        }
      },
    };
  }
</script>

<div
  class="card"
  class:row={variant === "row"}
  class:selected
  class:picked
  class:dragging
  class:drop-before={dropEdge === "before"}
  class:drop-after={dropEdge === "after"}
  data-testid="ticket-card"
  data-picked={picked ? "true" : undefined}
  data-id={ticket.id}
  use:cardInteractions
>
  <a class="open" {href} draggable="false" data-testid="card-open">
    <span class="head">
      <!-- B1 (TCK-0035): the card's status travels WITH it — the six
           semantic tokens on one dot, so a card is readable even when its
           column (or the viewport) is off-screen. -->
      <span class="dot" style={`background:${statusColor(ticket.status)}`} aria-hidden="true"></span>
      <span class="id">{ticket.id}</span>
      {#if parentId}
        <span
          class="parent-chip"
          data-parent-chip
          data-testid="card-parent"
          data-parent={parentId}
          title={parentTitle ? `Parent: ${parentId} · ${parentTitle}` : `Parent: ${parentId}`}
        ><span aria-hidden="true">↑</span><span class="sr">parent</span> <span class="pfx"
            >{parentId.slice(0, parentId.lastIndexOf("-") + 1)}</span
          >{parentId.slice(parentId.lastIndexOf("-") + 1)}</span>
      {/if}
    </span>
    <!-- TCK-0109: the full title on hover — the clamp can cut it. -->
    <span class="title" data-testid="card-title" title={ticket.title}>{ticket.title}</span>
    {#if progress}
      <span class="family">
        <span
          class="progress"
          data-show-children
          data-testid="card-progress"
          title={progressTitle}
        >
          <span class="bar" aria-hidden="true"
            ><span class="fill" style={`width:${Math.round((progress.closed / progress.total) * 100)}%`}></span></span
          >
          <span class="frac">{progress.closed}/{progress.total}<span class="sr"> children closed</span></span>
        </span>
        {#if mismatch && ticket.suggested_status}
          <span
            class="badge mismatch"
            data-testid="card-mismatch"
            title={`Children suggest ${ticket.suggested_status} — this ticket is in ${ticket.status}`}
          ><span aria-hidden="true">→</span><span class="sr">children suggest</span> {ticket.suggested_status}</span>
        {/if}
      </span>
    {/if}
    <span class="badges">
      {#if ticket.theme && showTheme}
        <ThemeChip slug={ticket.theme} label={themeName ?? undefined} color={themeColor} />
      {/if}
      {#if ticket.assignee}
        <!-- TCK-0137: who holds it (read-only). -->
        <span class="badge assignee" class:expired={hold?.expired} title={hold?.title ?? `claimed by ${ticket.assignee}`}>
          <span class="who" data-testid="card-assignee">{actorText(ticket.assignee, true)}</span>
          {#if hold}
            <span class="hold" data-testid="card-hold">{hold.text}</span>
          {/if}
        </span>
        {#if hold?.until}
          <span class="until" data-testid="card-until" title={hold.title}>{hold.until}</span>
        {/if}
      {/if}
      {#if lacksSpec(ticket)}
        <span class="badge no-spec" data-testid="card-no-spec" title="In todo without a spec. Todo means ready to implement.">
          no spec
        </span>
      {/if}
      {#if openQuestions > 0}
        <span
          class="badge questions"
          data-testid="open-questions-badge"
          title="{openQuestions} open question{openQuestions === 1 ? '' : 's'} — answer in the questions inbox"
        >
          {openQuestions}Q
        </span>
      {/if}
      {#if waiting}
        <span
          class="badge waiting"
          class:agent={waiting === "agent"}
          data-testid="card-waiting"
          title={`Cannot start before this is answered:\n${questionsText(blockingQuestions)}`}
        >
          waiting on {waiting}
        </span>
      {/if}
      {#if blocked}
        <span class="badge blocked" data-testid="blocked-indicator" title={blocked}>⛓ blocked</span>
      {/if}
      <!-- TCK-0059 / TCK-0098 / TCK-0108: the card's time in its current
           status — always an AGE ("3w", never a bare date), right-aligned
           muted text, with the absolute since/created/updated stamps on
           the tooltip. -->
      <span class="age" data-testid="card-age" title={ageTitle}>{compactAge(statusSince)}</span>
    </span>
  </a>
  <!-- TCK-0109: the kebab floats in the top-right corner (on the id row)
       instead of claiming a full-height column — the title and footer run
       to the card's padding. -->
  <span class="menu-slot">
    <CardMenu
      currentStatus={ticket.status}
      currentTheme={ticket.theme}
      {themes}
      onMove={onMove}
      onOpen={open}
      onCopyId={() => onCopyId(ticket)}
      {onMoveTop}
      {onMoveBottom}
      {onSetTheme}
      {onCopyBrief}
      {onDelete}
      hasParent={parentId !== null}
      {onSetParent}
      {onNewChild}
      onOpenParent={parentId && onOpenParent ? () => onOpenParent(parentId!) : undefined}
      onShowChildren={progress ? onShowChildren : undefined}
    />
  </span>
</div>

<style>
  .card {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: grab;
    display: flex;
    /* relative anchors the floating kebab (TCK-0109) — and documents the
       TCK-0039 trap: this scoped rule out-specifies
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
    color: inherit;
    cursor: pointer;
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--tk-space-2);
    min-width: 0;
    padding: var(--tk-space-3);
    text-decoration: none;
    /* TCK-0098: no native link drag image fighting the pointer DnD. */
    -webkit-user-drag: none;
  }
  .head {
    align-items: center;
    padding-right: 1.5rem; /* the floating kebab's corner */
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
  /* TCK-0098: the id never wraps (it used to break as TCK- / 0067 when
     a long theme chip shared its row). */
  .id {
    font-family: var(--tk-font-mono);
    white-space: nowrap;
  }
  .title {
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    color: var(--tk-text);
    display: -webkit-box;
    font-size: var(--tk-font-size);
    overflow: hidden;
    /* TCK-0109: an unbroken token (a test name, a path) wraps instead of
       running off the edge — so the clamp's ellipsis actually shows. */
    overflow-wrap: anywhere;
  }
  /* TCK-0109: hover/focus reveal on fine pointers; the cursor's card, an
     open menu and touch screens (the kebab is the touch move path,
     TCK-0078) always show it. */
  .menu-slot {
    opacity: 0;
    position: absolute;
    right: var(--tk-space-1);
    top: var(--tk-space-2);
    transition: opacity 0.1s;
  }
  .card:hover .menu-slot,
  .card:focus-within .menu-slot,
  .card.selected .menu-slot,
  .menu-slot:has(:global([aria-expanded="true"])) {
    opacity: 1;
  }
  /* The open menu's fixed layer lives inside this slot, so the slot must
     outrank its neighbours: while the fade runs (opacity < 1) the slot is
     its own stacking context, and later cards/rows and the list's sticky
     headers (z 1) would paint over the menu. Open = on top, no fade.
     :global — the trigger is bits-rendered (no Svelte scope class), so a
     scoped `[aria-expanded]` inside :has() would never match. */
  .menu-slot:has(:global([aria-expanded="true"])) {
    transition: none;
    z-index: 20;
  }
  @media (hover: none) {
    .menu-slot {
      opacity: 1;
    }
  }
  /* TCK-0112: the list row — id · title (one line) · chips · age, a
     hairline between rows instead of a card frame. */
  .card.row {
    background: none;
    border: none;
    border-bottom: 1px solid var(--tk-border);
    border-radius: 0;
    cursor: default;
  }
  .card.row:hover {
    background: color-mix(in srgb, var(--tk-accent) 5%, transparent);
  }
  .card.row.selected {
    background: color-mix(in srgb, var(--tk-accent) 8%, transparent);
    box-shadow: inset 2px 0 0 var(--tk-accent);
  }
  .card.row.picked {
    background: color-mix(in srgb, var(--tk-accent) 12%, transparent);
  }
  /* TCK-veh6: the dragged row keeps its slot; the line is where it will
     land. */
  .card.row.dragging {
    opacity: 0.4;
  }
  .card.row.drop-before::before,
  .card.row.drop-after::after {
    background: var(--tk-accent);
    content: "";
    height: 2px;
    left: 0;
    pointer-events: none;
    position: absolute;
    right: 0;
  }
  .card.row.drop-before::before {
    top: 0;
  }
  .card.row.drop-after::after {
    bottom: -1px; /* over the hairline */
  }
  .card.row .open {
    align-items: center;
    flex-direction: row;
    gap: var(--tk-space-3);
    padding: var(--tk-space-2) 2.25rem var(--tk-space-2) var(--tk-space-3);
  }
  .card.row .head {
    flex: none;
    padding-right: 0;
  }
  .card.row .title {
    display: block;
    flex: 1;
    min-width: 0;
    overflow-wrap: normal;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .card.row .badges {
    flex: none;
    flex-wrap: nowrap;
  }
  .card.row .age {
    margin-left: 0;
    min-width: 2.5rem;
    text-align: right;
  }
  /* Centered by flex, never a transform: a transformed ancestor becomes
     the containing block (and stacking context) of the menu's fixed
     layer, which then paints under the next rows. */
  .card.row .menu-slot {
    align-items: center;
    bottom: 0;
    display: flex;
    top: 0;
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
    margin-left: auto; /* the footer's right edge */
    white-space: nowrap;
  }
  /* TCK-0116: the parent chip — a muted mono id on the id row (it never
     wraps; it yields with an ellipsis before the kebab's corner). */
  .parent-chip {
    border: 1px solid var(--tk-border);
    border-radius: 999px;
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
    line-height: 1;
    min-width: 0;
    overflow: hidden;
    padding: 2px 6px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .parent-chip:hover {
    border-color: var(--tk-accent);
    color: var(--tk-text);
  }
  /* TCK-0116: a parent's progress line — thin bar + k/n, then the
     mismatch badge; its own row on cards (the footer stays as it was). */
  .family {
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
    min-width: 0;
  }
  .progress {
    align-items: center;
    display: inline-flex;
    flex: 1;
    gap: var(--tk-space-2);
    max-width: 12rem;
    min-width: 0;
  }
  .progress .bar {
    background: color-mix(in srgb, var(--tk-text-muted) 22%, transparent);
    border-radius: 999px;
    flex: 1;
    height: 4px;
    min-width: 2rem;
    overflow: hidden;
  }
  .progress .fill {
    background: var(--tk-status-done);
    display: block;
    height: 100%;
  }
  .progress:hover .bar {
    outline: 1px solid var(--tk-accent);
  }
  .frac {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .badge.mismatch {
    background: color-mix(in srgb, var(--tk-status-doing) 10%, transparent);
    border: 1px dashed color-mix(in srgb, var(--tk-status-doing) 60%, transparent);
    border-radius: 999px;
    color: var(--tk-status-doing-ink);
    font-size: var(--tk-font-size-xs);
    line-height: 1;
    padding: 2px 7px;
    white-space: nowrap;
  }
  .sr {
    clip: rect(0 0 0 0);
    height: 1px;
    overflow: hidden;
    position: absolute;
    white-space: nowrap;
    width: 1px;
  }
  .card.row .family {
    flex: none;
  }
  .card.row .progress {
    flex: none;
    width: 5.5rem;
  }
  /* TCK-0116: phone-width list rows — the title keeps the room: the
     parent chip drops its project prefix (↑ 0116 — the tooltip has the
     full id) and the progress line drops its bar (k/n stays). */
  @media (max-width: 40rem) {
    .card.row .parent-chip .pfx {
      display: none;
    }
    .card.row .progress {
      width: auto;
    }
    .card.row .progress .bar {
      display: none;
    }
    /* TCK-6whs: the title keeps the room; an expired lease still shows. */
    .card.row .badge.assignee:not(.expired) .hold,
    .card.row .badge.assignee.expired .who,
    .card.row .until {
      display: none;
    }
    .card.row .badge.assignee.expired .hold::before {
      content: none;
    }
    /* TCK-ma7j, TCK-p3gf: room for one of these and the age on one line;
       the other badges wrap above it. */
    .card.row .badges:has(.no-spec, .waiting, .blocked) {
      flex-wrap: wrap;
      justify-content: flex-end;
      max-width: 7.5rem;
      row-gap: var(--tk-space-1);
    }
  }
  .badge.assignee {
    border: 1px solid var(--tk-border);
    border-radius: 999px;
    color: var(--tk-text-muted);
    display: inline-flex;
    gap: 0.5ch;
    line-height: 1;
    max-width: 100%;
    padding: 2px 7px;
    white-space: nowrap;
  }
  /* TCK-6whs: the name yields, the time never does. */
  .badge.assignee .who {
    line-height: 1.2;
    margin: -0.1em 0;
    max-width: 18ch;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .badge.assignee .hold {
    flex: none;
    font-variant-numeric: tabular-nums;
  }
  .badge.assignee .hold::before {
    content: "· ";
  }
  .badge.assignee.expired {
    border: 1px dashed color-mix(in srgb, var(--tk-status-doing) 60%, transparent);
    color: var(--tk-status-doing-ink);
  }
  .until {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    font-variant-numeric: tabular-nums;
    line-height: 1;
    white-space: nowrap;
  }
  .badge.no-spec {
    border: 1px dashed color-mix(in srgb, var(--tk-status-doing) 60%, transparent);
    border-radius: 999px;
    color: var(--tk-status-doing-ink);
    line-height: 1;
    padding: 2px 7px;
    white-space: nowrap;
  }
  .badge.questions {
    background: color-mix(in srgb, var(--tk-status-doing) 10%, transparent);
    border: 1px solid color-mix(in srgb, var(--tk-status-doing) 45%, transparent);
    border-radius: 999px;
    color: var(--tk-status-doing-ink);
    line-height: 1;
    padding: 2px 7px;
    white-space: nowrap;
  }
  /* TCK-p3gf: filled, where every other badge is an outline: this one
     wants the reader. Handed back to the agent, it is an outline too. */
  .badge.waiting {
    background: var(--tk-status-doing-ink);
    border: 1px solid transparent;
    border-radius: 999px;
    color: var(--tk-surface);
    line-height: 1;
    padding: 2px 7px;
    white-space: nowrap;
  }
  .badge.waiting.agent {
    background: none;
    border-color: var(--tk-border);
    color: var(--tk-text-muted);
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
