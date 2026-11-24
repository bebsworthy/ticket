<script lang="ts">
  // CardMenu — the kebab menu on a board card (TCK-0024): the keyboard/AT
  // move path ("Move to…" exposes all six statuses), plus "Open" and
  // "Copy ID". Two pages (root / move-to) instead of a nested submenu —
  // the flip keeps focus inside the menu, Escape closes and restores
  // focus to the kebab button.
  //
  // TCK-0069: the menu is a Bits UI DropdownMenu now. The hand-rolled
  // keyboard roving, Escape/restore, outside-press dismissal, and the
  // TCK-0045 inline-fixed anchoring are replaced by the primitive
  // (floating-ui places the content FIXED, so the column-body and
  // lane-grid scrollers can't clip it; the content's z-index is synced to
  // its wrapper by bits). Content renders inline (no portal) so
  // test-scoped DOM queries keep seeing the testids.
  //
  // Two things stay hand-rolled on purpose:
  // - scroll-closes: the menu anchors to the kebab's CURRENT rect, so any
  //   scroll would slide the wrong cards under it. (capture: scroll does
  //   not bubble, but inner scrollers' events still pass the window
  //   capture phase — exactly what this listens to.)
  // - initial focus + focus-follows-flip: the first enabled item is
  //   focused from here (preventScroll — focus() must not scroll the
  //   column body to "reveal" the menu; the whole column jumped under the
  //   old dropdown, TCK-0045) instead of the scope's open-autofocus, which
  //   races the page flip and lands on the container. Items are divs
  //   (bits), so the enabled filter is [data-disabled].
  //
  // TCK-0098: the root page grew the rest of the card's verbs — Move to
  // top / bottom (open statuses only: closed columns carry no rank),
  // Set theme… (a third page, same flip mechanics as Move to…), Copy
  // brief, and Delete… (danger-colored, behind Board's confirm). Each
  // optional verb renders only when its handler is passed.
  //
  // TCK-0116: the parent verbs — Set parent… (Change parent… when one is
  // set), New child, Open parent (only when there is one) and Show
  // children (only on a parent) — the keyboard/AT path for the card's
  // parent chip and progress line.
  import { DropdownMenu } from "bits-ui";
  import { STATUS_ORDER } from "../lib/statusColor.ts";

  let {
    currentStatus,
    currentTheme = null,
    themes = [],
    onMove,
    onOpen,
    onCopyId,
    onMoveTop,
    onMoveBottom,
    onSetTheme,
    onCopyBrief,
    onDelete,
    hasParent = false,
    onSetParent,
    onNewChild,
    onOpenParent,
    onShowChildren,
  }: {
    /** The card's effective status (disabled entry in the move list). */
    currentStatus: string;
    /** TCK-0098: the card's theme slug (disabled entry on the theme page). */
    currentTheme?: string | null;
    /** TCK-0098: the registry rows the Set theme page offers. */
    themes?: { slug: string; name: string }[];
    onMove: (status: string) => void;
    onOpen: () => void;
    onCopyId: () => void;
    /** TCK-0098: rank verbs — Board passes them for open statuses only. */
    onMoveTop?: () => void;
    onMoveBottom?: () => void;
    /** TCK-0098: null clears the theme. */
    onSetTheme?: (slug: string | null) => void;
    onCopyBrief?: () => void;
    onDelete?: () => void;
    /** TCK-0116: the card has a parent (Set → Change parent…). */
    hasParent?: boolean;
    onSetParent?: () => void;
    onNewChild?: () => void;
    /** Passed only when the card has a parent. */
    onOpenParent?: () => void;
    /** Passed only when the card has children. */
    onShowChildren?: () => void;
  } = $props();

  let open = $state(false);
  let page = $state<"root" | "move" | "theme">("root");
  let menuEl: HTMLElement | null = $state(null);
  let kebabEl: HTMLElement | null = $state(null);
  /** The placement side — flipped synchronously by our clamp below the
   * moment a page's measured height no longer fits under the kebab (bits'
   * own flip waits on a ResizeObserver round-trip; the old menu flipped in
   * the same tick as the page change). */
  let menuSide = $state<"top" | "bottom">("bottom");

  // Focus the first enabled item whenever a page shows (open or flip).
  // `menuEl` is read inside the effect on purpose: the ref lands after
  // mount (bits attaches it in its own effect), so the re-run when it
  // arrives is the one that finds items to focus.
  function focusFirstItem(menu: HTMLElement | null): void {
    queueMicrotask(() => {
      menu
        ?.querySelector<HTMLDivElement>('[data-menu-item]:not([data-disabled])')
        ?.focus({ preventScroll: true });
    });
  }

  $effect(() => {
    if (!open) return;
    const menu = menuEl;
    page;
    focusFirstItem(menu);
  });

  // Any scroll closes the menu — see the header note (TCK-0045).
  $effect(() => {
    if (!open) return;
    const onScroll = (event: Event): void => {
      // TCK-0098: the menu's OWN scroll (a long Set theme page) is not a
      // board scroll — the anchor did not move.
      if (menuEl && event.target instanceof Node && menuEl.contains(event.target)) return;
      open = false;
      page = "root";
    };
    window.addEventListener("scroll", onScroll, true);
    return () => window.removeEventListener("scroll", onScroll, true);
  });

  // Viewport clamp + flip (TCK-0045): the old anchoring formula
  // right-aligned the menu to the kebab, clamped both viewport edges, and
  // flipped above the kebab when the page's MEASURED height no longer fit
  // below. This reproduces that contract from the kebab's rect + the
  // menu's own box (never from the wrapper's transient position — bits
  // rewrites that while placing), flipping the placement side
  // synchronously on the state change.
  $effect(() => {
    if (!open) return;
    const menu = menuEl;
    const kebab = kebabEl;
    page;
    if (!menu || !kebab) return;
    const clamp = (): void => {
      menu.style.maxHeight = "";
      const width = menu.offsetWidth;
      const height = menu.offsetHeight;
      if (width === 0 || height === 0) return;
      const k = kebab.getBoundingClientRect();
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      // vertical: flip above when below would overflow and above fits; where
      // neither does, the roomier side, and the menu scrolls inside
      const below = vh - 12 - k.bottom;
      const above = k.top - 12;
      const desired = height <= below || (height > above && below >= above) ? "bottom" : "top";
      if (desired !== menuSide) menuSide = desired;
      if (height > below && height > above) menu.style.maxHeight = `${Math.floor(Math.max(below, above))}px`;
      // horizontal: right edge on the kebab's right edge, clamped inward
      const left = k.right - width;
      const clamped = Math.max(8, Math.min(left, vw - width - 8));
      const dx = Math.round(clamped - left);
      menu.style.translate = dx ? `${dx}px 0` : "";
    };
    queueMicrotask(clamp);
    window.addEventListener("resize", clamp);
    return () => window.removeEventListener("resize", clamp);
  });

  function flip(next: "root" | "move" | "theme"): void {
    page = next;
  }

  function pick(status: string): void {
    open = false;
    page = "root";
    onMove(status);
  }

  function pickTheme(slug: string | null): void {
    open = false;
    page = "root";
    onSetTheme?.(slug);
  }
</script>

<!-- data-menu-root: the card's click-to-open handler ignores clicks that
     start inside the menu (TicketCard) — the flip/select clicks bubble
     through the card, exactly as the hand-rolled menu's did. -->
<span class="wrap" data-menu-root>
  <DropdownMenu.Root
    bind:open
    onOpenChange={(next) => {
      if (next) page = "root";
    }}
  >
    <DropdownMenu.Trigger
      type="button"
      class="kebab"
      data-no-drag
      data-testid="card-menu-button"
      aria-label="ticket actions"
      bind:ref={kebabEl}
    >
      ⋮
    </DropdownMenu.Trigger>
    {#if open}
      <DropdownMenu.Content
        class="menu"
        bind:ref={menuEl}
        data-testid="card-menu"
        loop
        align="end"
        side={menuSide}
        sideOffset={4}
        strategy="fixed"
        preventScroll={false}
        onOpenAutoFocus={(event) => event.preventDefault()}
      >
        {#if page === "root"}
          <DropdownMenu.Item
            data-menu-item
            closeOnSelect={false}
            onSelect={() => flip("move")}
            data-testid="card-menu-move"
          >
            Move to…
          </DropdownMenu.Item>
          {#if onMoveTop}
            <DropdownMenu.Item data-menu-item onSelect={onMoveTop} data-testid="card-menu-top">
              Move to top
            </DropdownMenu.Item>
          {/if}
          {#if onMoveBottom}
            <DropdownMenu.Item data-menu-item onSelect={onMoveBottom} data-testid="card-menu-bottom">
              Move to bottom
            </DropdownMenu.Item>
          {/if}
          {#if onSetTheme}
            <DropdownMenu.Item
              data-menu-item
              closeOnSelect={false}
              onSelect={() => flip("theme")}
              data-testid="card-menu-theme"
            >
              Set theme…
            </DropdownMenu.Item>
          {/if}
          {#if onSetParent || onNewChild || onOpenParent || onShowChildren}
            <DropdownMenu.Separator class="sep" />
          {/if}
          {#if onSetParent}
            <DropdownMenu.Item data-menu-item onSelect={onSetParent} data-testid="card-menu-set-parent">
              {hasParent ? "Change parent…" : "Set parent…"}
            </DropdownMenu.Item>
          {/if}
          {#if onOpenParent}
            <DropdownMenu.Item data-menu-item onSelect={onOpenParent} data-testid="card-menu-open-parent">
              Open parent
            </DropdownMenu.Item>
          {/if}
          {#if onNewChild}
            <DropdownMenu.Item data-menu-item onSelect={onNewChild} data-testid="card-menu-new-child">
              New child
            </DropdownMenu.Item>
          {/if}
          {#if onShowChildren}
            <DropdownMenu.Item data-menu-item onSelect={onShowChildren} data-testid="card-menu-show-children">
              Show children
            </DropdownMenu.Item>
          {/if}
          <DropdownMenu.Separator class="sep" />
          <DropdownMenu.Item data-menu-item onSelect={onOpen} data-testid="card-menu-open">
            Open
          </DropdownMenu.Item>
          <DropdownMenu.Item data-menu-item onSelect={onCopyId} data-testid="card-menu-copy">
            Copy ID
          </DropdownMenu.Item>
          {#if onCopyBrief}
            <DropdownMenu.Item data-menu-item onSelect={onCopyBrief} data-testid="card-menu-brief">
              Copy brief
            </DropdownMenu.Item>
          {/if}
          {#if onDelete}
            <DropdownMenu.Separator class="sep" />
            <DropdownMenu.Item data-menu-item data-danger onSelect={onDelete} data-testid="card-menu-delete">
              Delete…
            </DropdownMenu.Item>
          {/if}
        {:else if page === "theme"}
          <DropdownMenu.Item
            data-menu-item
            closeOnSelect={false}
            onSelect={() => flip("root")}
            data-testid="card-menu-back"
          >
            ‹ Back
          </DropdownMenu.Item>
          <DropdownMenu.Item
            data-menu-item
            data-theme=""
            disabled={currentTheme === null}
            onSelect={() => pickTheme(null)}
            data-testid="card-menu-theme-option"
          >
            No theme
          </DropdownMenu.Item>
          {#each themes as row (row.slug)}
            <DropdownMenu.Item
              data-menu-item
              data-theme={row.slug}
              disabled={row.slug === currentTheme}
              onSelect={() => pickTheme(row.slug)}
              data-testid="card-menu-theme-option"
            >
              {row.name}
            </DropdownMenu.Item>
          {/each}
        {:else}
          <DropdownMenu.Item
            data-menu-item
            closeOnSelect={false}
            onSelect={() => flip("root")}
            data-testid="card-menu-back"
          >
            ‹ Back
          </DropdownMenu.Item>
          {#each STATUS_ORDER as status (status)}
            <DropdownMenu.Item
              data-menu-item
              data-status={status}
              disabled={status === currentStatus}
              onSelect={() => pick(status)}
              data-testid="card-menu-status"
            >
              {status}
            </DropdownMenu.Item>
          {/each}
        {/if}
      </DropdownMenu.Content>
    {/if}
  </DropdownMenu.Root>
</span>

<style>
  .wrap {
    position: relative;
  }
  /* The kebab button and the menu div are rendered by bits (the class
     prop arrives verbatim — no Svelte scope hash), so both are reached
     through :global from the local .wrap anchor. The items ARE template
     elements, but they are addressed through the bits-rendered menu div,
     so their rules ride the same :global chain. */
  .wrap :global(.kebab) {
    background: none;
    border: none;
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    line-height: 1;
    padding: 2px 6px;
  }
  .wrap :global(.kebab:hover),
  .wrap :global(.kebab:focus-visible) {
    background: var(--tk-bg);
    color: var(--tk-text);
  }
  .wrap :global(.menu) {
    background: var(--tk-surface-raised, var(--tk-surface));
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    box-shadow: var(--tk-shadow-pop, 0 4px 14px rgb(0 0 0 / 12%));
    display: flex;
    flex-direction: column;
    min-width: 9rem;
    padding: var(--tk-space-1);
    /* TCK-0045: the fixed positioning that escapes the column-body and
       lane-grid scrollers lives on bits' floating WRAPPER now (strategy
       "fixed"); the content must stay IN FLOW inside it or the wrapper's
       measurements collapse to zero and every placement decision with
       them. The wrapper mirrors this z-index once painted. */
    z-index: 30;
  }
  .wrap :global(.menu [data-menu-item]) {
    background: none;
    border: none;
    border-radius: var(--tk-radius);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
    text-align: left;
  }
  .wrap :global(.menu [data-menu-item]:hover:not([data-disabled])),
  .wrap :global(.menu [data-menu-item]:focus-visible) {
    background: var(--tk-bg);
  }
  .wrap :global(.menu [data-menu-item][data-disabled]) {
    color: var(--tk-text-muted);
    cursor: default;
    opacity: 0.6;
  }
  /* TCK-0098: the destructive verb reads red (the .tk-btn-danger ink),
     set off by a hairline separator like the verb groups above it. */
  .wrap :global(.menu [data-menu-item][data-danger]) {
    color: var(--tk-danger);
  }
  .wrap :global(.menu [data-menu-item][data-danger]:hover),
  .wrap :global(.menu [data-menu-item][data-danger]:focus-visible) {
    background: color-mix(in srgb, var(--tk-danger) 10%, var(--tk-surface));
  }
  .wrap :global(.menu .sep) {
    background: var(--tk-border);
    height: 1px;
    margin: var(--tk-space-1) 0;
  }
  /* The theme page can outgrow a short viewport: it scrolls inside. */
  .wrap :global(.menu) {
    max-height: min(24rem, calc(100vh - 2rem));
    overflow-y: auto;
  }
  /* TCK-0078 (F7): coarse-pointer tap floor for the menu rows. */
  @media (pointer: coarse) {
    .wrap :global(.menu [data-menu-item]) {
      align-items: center;
      display: flex;
      min-height: 2.25rem;
    }
  }
</style>
