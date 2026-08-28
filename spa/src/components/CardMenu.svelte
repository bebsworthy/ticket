<script lang="ts">
  // CardMenu — the kebab menu on a board card (TCK-0024): the keyboard/AT
  // move path ("Move to…" exposes all six statuses), plus "Open" and
  // "Copy ID". Two pages (root / move-to) instead of a nested submenu —
  // arrows cycle the visible page's items, Escape closes and restores
  // focus to the kebab button, outside clicks close.
  //
  // TCK-0045: the popover layer is INLINE-fixed to the kebab's viewport
  // rect. The old absolute dropdown was clipped flush at the column-body
  // scroller's edge (and again by the horizontal lane grid — `overflow-x`
  // makes overflow-y compute to auto), leaving ~3 of 7 rows reachable, and
  // focusing the first item auto-scrolled the whole column. Any scroll now
  // closes the menu instead of sliding the board under it.
  import { STATUS_ORDER } from "../lib/statusColor.ts";

  let {
    currentStatus,
    onMove,
    onOpen,
    onCopyId,
  }: {
    /** The card's effective status (disabled entry in the move list). */
    currentStatus: string;
    onMove: (status: string) => void;
    onOpen: () => void;
    onCopyId: () => void;
  } = $props();

  let open = $state(false);
  let page = $state<"root" | "move">("root");
  let menuEl: HTMLElement | undefined = $state();
  let kebabEl: HTMLButtonElement | undefined = $state();

  function toggle(): void {
    open = !open;
    page = "root";
  }

  function close(returnFocus: boolean): void {
    open = false;
    page = "root";
    if (returnFocus) kebabEl?.focus();
  }

  // Focus the first enabled item whenever a page shows (open or flip).
  // Flips matter too: the previously focused button unmounts with the old
  // page, so without a re-focus the browser drops focus to <body> and the
  // menu's keys (the handler lives on the menu div) go dead until Tab.
  // preventScroll: focus() would scroll the column body to "reveal" the
  // menu — the whole column jumped under the old dropdown (TCK-0045).
  $effect(() => {
    if (!open) return;
    const menu = menuEl;
    const showing = page;
    if (!menu) return;
    queueMicrotask(() => {
      if (showing !== page) return; // a later flip queued its own focus
      menu.querySelector<HTMLButtonElement>('[data-menu-item]:not([disabled])')?.focus({
        preventScroll: true,
      });
    });
  });

  // TCK-0045: anchor the menu INLINE-fixed from the kebab's viewport rect.
  // Fixed escapes both scroll containers that clipped the old absolute
  // dropdown (column body, lane grid); left/top are inline because they
  // are computed per-open, flip above the kebab when below would overflow
  // the viewport. `page` is read so flips (which change the height)
  // re-anchor.
  $effect(() => {
    if (!open) return;
    const menu = menuEl;
    const kebab = kebabEl;
    page;
    if (!menu || !kebab) return;
    const k = kebab.getBoundingClientRect();
    const m = menu.getBoundingClientRect();
    const gap = 4; // var(--tk-space-1)
    const margin = 8;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const left = Math.min(Math.max(k.right - m.width, margin), Math.max(margin, vw - m.width - margin));
    let top = k.bottom + gap;
    if (top + m.height > vh - margin) {
      const above = k.top - m.height - gap;
      top = above >= margin ? above : Math.max(margin, vh - m.height - margin);
    }
    menu.style.left = `${Math.round(left)}px`;
    menu.style.top = `${Math.round(top)}px`;
  });

  // Any scroll closes the menu: it is anchored to the kebab's CURRENT
  // rect, so a scrolled board would slide the wrong cards under it.
  // (capture: scroll does not bubble, but inner scrollers' events still
  // pass the window capture phase — exactly what this listens to.)
  $effect(() => {
    if (!open) return;
    const onScroll = (): void => close(false);
    window.addEventListener("scroll", onScroll, true);
    return () => window.removeEventListener("scroll", onScroll, true);
  });

  // Outside press closes (pointerdown so it wins the race with item clicks
  // elsewhere; focus stays wherever the user pressed).
  $effect(() => {
    if (!open) return;
    const onDown = (event: PointerEvent): void => {
      const target = event.target as Element | null;
      if (target?.closest("[data-menu-root]")) return;
      close(false);
    };
    window.addEventListener("pointerdown", onDown);
    return () => window.removeEventListener("pointerdown", onDown);
  });

  function onKeyDown(event: KeyboardEvent): void {
    const items = [...(menuEl?.querySelectorAll<HTMLButtonElement>('[data-menu-item]:not([disabled])') ?? [])];
    const index = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (items.length === 0) return;
      const delta = event.key === "ArrowDown" ? 1 : -1;
      const next = items[(index + delta + items.length) % items.length] as HTMLButtonElement;
      next.focus();
    } else if (event.key === "Escape") {
      event.preventDefault();
      close(true);
    }
  }

  function pick(status: string): void {
    close(true);
    onMove(status);
  }
</script>

<span class="wrap" data-menu-root>
  <button
    type="button"
    class="kebab"
    data-no-drag
    data-testid="card-menu-button"
    aria-haspopup="menu"
    aria-expanded={open}
    aria-label="ticket actions"
    bind:this={kebabEl}
    onclick={toggle}
  >
    ⋮
  </button>
  {#if open}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div class="menu" role="menu" tabindex="-1" bind:this={menuEl} onkeydown={onKeyDown} data-testid="card-menu">
      {#if page === "root"}
        <button type="button" role="menuitem" data-menu-item onclick={() => (page = "move")} data-testid="card-menu-move">
          Move to…
        </button>
        <button type="button" role="menuitem" data-menu-item onclick={onOpen}>
          Open
        </button>
        <button type="button" role="menuitem" data-menu-item onclick={onCopyId} data-testid="card-menu-copy">
          Copy ID
        </button>
      {:else}
        <button type="button" role="menuitem" data-menu-item onclick={() => (page = "root")} data-testid="card-menu-back">
          ‹ back
        </button>
        {#each STATUS_ORDER as status (status)}
          <button
            type="button"
            role="menuitem"
            data-menu-item
            data-status={status}
            disabled={status === currentStatus}
            onclick={() => pick(status)}
            data-testid="card-menu-status"
          >
            {status}
          </button>
        {/each}
      {/if}
    </div>
  {/if}
</span>

<style>
  .wrap {
    position: relative;
  }
  .kebab {
    background: none;
    border: none;
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    line-height: 1;
    padding: 2px 6px;
  }
  .kebab:hover,
  .kebab:focus-visible {
    background: var(--tk-bg);
    color: var(--tk-text);
  }
  .menu {
    background: var(--tk-surface-raised, var(--tk-surface));
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    box-shadow: var(--tk-shadow-pop, 0 4px 14px rgb(0 0 0 / 12%));
    display: flex;
    flex-direction: column;
    min-width: 9rem;
    padding: var(--tk-space-1);
    /* TCK-0045: fixed (left/top inline from the kebab's rect) — absolute
       was clipped by the column-body and lane-grid scrollers. */
    position: fixed;
    z-index: 30;
  }
  .menu button {
    background: none;
    border: none;
    border-radius: var(--tk-radius);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
    text-align: left;
  }
  .menu button:hover:not([disabled]),
  .menu button:focus-visible {
    background: var(--tk-bg);
  }
  .menu button[disabled] {
    color: var(--tk-text-muted);
    cursor: default;
    opacity: 0.6;
  }
</style>
