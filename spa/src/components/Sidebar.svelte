<script lang="ts">
  // The shell's navigation (TCK-f5at): a sidebar, open or folded to icons
  // (lib/layout.svelte.ts); at phone width a slim row whose menu button
  // opens the same content as a modal panel. Every entry is a real link —
  // ⌘-click opens a tab. Without a project (`/q`, a 404 outside any) only
  // the project menu, search, help and the color theme are left.
  import { Dialog } from "bits-ui";
  import { tick } from "svelte";
  import { help } from "../lib/help.svelte.ts";
  import { layout } from "../lib/layout.svelte.ts";
  import { togglePalette } from "../lib/palette.svelte.ts";
  import { isPlainClick, router, type Section } from "../lib/router.svelte.ts";
  import { currentSection, newTicketIn, views } from "../lib/ticketViews.svelte.ts";
  import Icon from "./Icon.svelte";
  import ProjectSwitcher from "./ProjectSwitcher.svelte";
  import QuestionsBadge from "./QuestionsBadge.svelte";
  import ThemeToggle from "./ThemeToggle.svelte";

  let { code }: { code: string | null } = $props();

  const folded = $derived(!layout.phone && layout.folded);
  const section = $derived(currentSection());
  const LABEL: Record<Section, string> = {
    board: "Board",
    list: "List",
    timeline: "Timeline",
    streams: "Streams",
    questions: "Questions",
    docs: "Docs",
    activity: "Activity",
    themes: "Themes",
  };

  /** The phone row's name of the page. */
  const page = $derived.by(() => {
    const route = router.route;
    switch (route.name) {
      case "detail":
        return route.id;
      case "question":
        return "Question";
      case "inbox":
        return "All questions";
      case "notfound":
        return "Page not found";
      case "root":
        return "";
      default:
        return LABEL[route.name];
    }
  });

  // Any navigation closes the panel, and so does leaving phone width.
  $effect(() => {
    void router.route;
    void layout.phone;
    layout.panel = false;
  });

  /** The ⌘K hint in the platform's own words. */
  const paletteKeys =
    typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent)
      ? "⌘K"
      : "Ctrl K";

  /** In-app link interception (TCK-0098's rule): a plain click routes
   * client-side; ⌘/ctrl/middle-click keep the browser's new-tab paths. */
  function follow(event: MouseEvent, path: string): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(path);
  }

  /** What opens next (palette, help) takes the focus, not the menu button. */
  let handedOver = false;

  function openPalette(): void {
    handedOver = layout.panel;
    layout.panel = false;
    togglePalette();
  }

  function openHelp(): void {
    handedOver = layout.panel;
    layout.panel = false;
    help.open = true;
  }

  // The fold button moves between the top and the foot: focus follows it.
  let aside: HTMLElement | undefined = $state();
  async function fold(): Promise<void> {
    layout.toggle();
    await tick();
    aside?.querySelector<HTMLElement>('[data-testid="nav-fold"]')?.focus();
  }
</script>

{#snippet link(name: Section, code: string, href: string)}
  <a
    class="item"
    class:on={section === name}
    {href}
    aria-current={section === name ? "page" : undefined}
    title={folded ? LABEL[name] : undefined}
    data-testid={`nav-${name}`}
    onclick={(event) => follow(event, href)}
  >
    <Icon {name} />
    <span class:sr={folded}>{LABEL[name]}</span>
    {#if name === "questions"}
      <span class="badge">
        {#key code}
          <QuestionsBadge {code} />
        {/key}
      </span>
    {/if}
  </a>
{/snippet}

{#snippet foldButton()}
  <button
    type="button"
    class="tk-iconbtn"
    aria-label={folded ? "Unfold the sidebar" : "Fold the sidebar"}
    aria-expanded={!folded}
    aria-keyshortcuts="["
    title={`${folded ? "Unfold" : "Fold"} the sidebar ([)`}
    data-testid="nav-fold"
    onclick={() => void fold()}
  >
    <Icon name="fold" />
  </button>
{/snippet}

{#snippet newTicket(short: boolean)}
  {#if code}
    <button
      type="button"
      class="tk-btn tk-btn-primary new"
      data-testid="nav-new-ticket"
      title={folded ? "New ticket" : undefined}
      onclick={() => newTicketIn(code)}
    >
      <Icon name="plus" /><span class:sr={short}>New ticket</span>
    </button>
  {/if}
{/snippet}

{#snippet content()}
  <div class="top">
    <ProjectSwitcher {code} {folded} />
    {#if !layout.phone && !folded}{@render foldButton()}{/if}
  </div>
  {#if !layout.phone}{@render newTicket(folded)}{/if}
  <button
    type="button"
    class={folded ? "item" : "search"}
    data-testid="nav-palette"
    aria-label="Search and commands"
    aria-keyshortcuts="Meta+K Control+K"
    title={folded ? `Search (${paletteKeys})` : undefined}
    onclick={openPalette}
  >
    <Icon name="search" />
    {#if !folded}<span>Search</span><kbd class="tk-kbd">{paletteKeys}</kbd>{/if}
  </button>
  {#if code}
    <nav aria-label="Views">
      {@render link("questions", code, `/${code}/q`)}
      <h2 class:sr={folded} id="nav-tickets">Tickets</h2>
      <div class="group" role="group" aria-labelledby="nav-tickets">
        {#each ["board", "list", "timeline", "streams"] as const as view (view)}
          {@render link(view, code, views.href(view, code))}
        {/each}
      </div>
      <h2 class:sr={folded} id="nav-project">Project</h2>
      <div class="group project" role="group" aria-labelledby="nav-project">
        {@render link("docs", code, `/${code}/docs`)}
        {@render link("activity", code, `/${code}/activity`)}
      </div>
      <span class="spacer"></span>
      {@render link("themes", code, `/${code}/themes`)}
    </nav>
  {:else}
    <span class="spacer"></span>
  {/if}
  <div class="foot">
    <button
      type="button"
      class="tk-iconbtn"
      data-testid="nav-help"
      aria-label="Keyboard shortcuts"
      title="Keyboard shortcuts (?)"
      onclick={openHelp}
    >
      <Icon name="help" />
    </button>
    <ThemeToggle />
    {#if folded}{@render foldButton()}{/if}
  </div>
{/snippet}

{#if layout.phone}
  <header class="row" data-testid="phone-row">
    <Dialog.Root bind:open={layout.panel}>
      <Dialog.Trigger type="button" class="tk-iconbtn" aria-label="Menu" data-testid="nav-menu">
        <Icon name="menu" />
      </Dialog.Trigger>
      <Dialog.Portal>
        <!-- Bits misses the first tap outside on touch screens. -->
        <Dialog.Overlay class="sidebar-scrim" onclick={() => (layout.panel = false)} />
        <Dialog.Content
          class="sidebar-panel"
          aria-label="Menu"
          data-testid="nav-panel"
          onCloseAutoFocus={(event: Event) => {
            if (handedOver) event.preventDefault();
            handedOver = false;
          }}
        >
          <div class="sidebar">{@render content()}</div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
    <span class="page" data-testid="phone-page">{page}</span>
    {@render newTicket(false)}
  </header>
{:else}
  <aside class="sidebar fixed" class:folded aria-label="Sidebar" data-testid="sidebar" bind:this={aside}>
    {@render content()}
  </aside>
{/if}

<style>
  .sidebar {
    --side-bg: color-mix(in srgb, var(--tk-text) 3%, var(--tk-bg));
    background: var(--side-bg);
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    min-height: 0;
    padding: calc(12px + env(safe-area-inset-top, 0px)) 10px calc(12px + env(safe-area-inset-bottom, 0px))
      calc(10px + env(safe-area-inset-left, 0px));
  }
  /* The document scrolls: the sidebar sticks to the window. */
  .sidebar.fixed {
    border-right: 1px solid var(--tk-border);
    flex: none;
    height: 100vh;
    height: 100dvh;
    overflow-x: clip;
    overflow-y: auto;
    position: sticky;
    top: 0;
    transition: width 0.14s ease;
    width: calc(208px + env(safe-area-inset-left, 0px));
  }
  .sidebar.folded {
    align-items: center;
    padding-left: calc(5px + env(safe-area-inset-left, 0px));
    padding-right: 5px;
    width: calc(52px + env(safe-area-inset-left, 0px));
  }
  @media (prefers-reduced-motion: reduce) {
    .sidebar.fixed {
      transition: none;
    }
  }
  .top {
    align-items: center;
    display: flex;
    gap: var(--tk-space-1);
  }
  /* Its state is the sidebar itself, not a pressed look. */
  .sidebar :global([data-testid="nav-fold"]:not(:hover)) {
    background: none;
    border-color: transparent;
    color: var(--tk-text-muted);
  }
  .new {
    font-weight: 600;
    gap: 10px;
    justify-content: center;
    min-height: 28px;
  }
  .folded .new {
    min-height: 28px;
    padding: 0;
    width: 38px;
  }
  /* The palette opener reads as a search field: label left, key hint right. */
  .search {
    align-items: center;
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    display: flex;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    gap: 8px;
    min-height: 28px;
    padding: 0 8px 0 10px;
  }
  .search:hover {
    border-color: var(--tk-accent);
    color: var(--tk-text);
  }
  .search kbd {
    margin-left: auto;
  }
  @media (pointer: coarse) {
    .search kbd {
      display: none; /* no keyboard to press it on */
    }
  }
  nav {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 2px;
    margin-top: var(--tk-space-1);
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .spacer {
    flex: 1;
    min-height: var(--tk-space-3);
  }
  h2 {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    font-weight: 600;
    margin: var(--tk-space-3) 10px 2px;
  }
  .item {
    align-items: center;
    background: none;
    border: 0;
    border-radius: var(--tk-radius);
    box-sizing: border-box;
    color: var(--tk-text-muted);
    cursor: pointer;
    display: flex;
    flex: none;
    font: inherit;
    gap: 10px;
    min-height: 28px;
    padding: 4px 10px;
    position: relative;
    text-decoration: none;
  }
  .item:hover {
    background: color-mix(in srgb, var(--tk-text) 6%, transparent);
    color: var(--tk-text);
  }
  .item.on {
    background: color-mix(in srgb, var(--tk-accent) 13%, var(--side-bg));
    color: var(--tk-text);
    font-weight: 600;
  }
  .item.on > :global(svg) {
    color: var(--tk-accent);
  }
  .badge {
    font-weight: 400;
    margin-left: auto;
  }
  .foot {
    align-items: center;
    display: flex;
    gap: var(--tk-space-1);
  }
  @media (pointer: coarse), (max-width: 48rem) {
    .item,
    .search {
      min-height: 40px;
    }
  }
  .folded nav {
    margin-top: 0;
  }
  .folded .item {
    justify-content: center;
    padding: 4px 0;
    width: 38px;
  }
  .folded .badge {
    position: absolute;
    right: -4px;
    top: -4px;
  }
  .folded .badge :global(.badge) {
    font-size: 10px;
  }
  /* Rules set Questions and the project's pages apart: between search and
     the views, and after them. */
  .folded nav > .item:first-child {
    margin-bottom: 11px;
    margin-top: 11px;
  }
  .folded .project > .item:first-child {
    margin-top: 11px;
  }
  .folded nav > .item:first-child::before,
  .folded nav > .item:first-child::after,
  .folded .project > .item:first-child::before {
    border-top: 1px solid var(--tk-border);
    content: "";
    left: 7px;
    position: absolute;
    right: 7px;
  }
  .folded nav > .item:first-child::before,
  .folded .project > .item:first-child::before {
    top: -6px;
  }
  .folded nav > .item:first-child::after {
    bottom: -6px;
  }
  .folded .foot {
    flex-direction: column;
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
  .row {
    align-items: center;
    border-bottom: 1px solid var(--tk-border);
    display: flex;
    gap: var(--tk-space-3);
    padding: calc(var(--tk-space-2) + env(safe-area-inset-top, 0px))
      calc(var(--tk-space-4) + env(safe-area-inset-right, 0px)) var(--tk-space-2)
      calc(var(--tk-space-3) + env(safe-area-inset-left, 0px));
  }
  .page {
    flex: 1;
    font-weight: 600;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Bits renders these, in a portal. */
  :global(.sidebar-scrim) {
    background: rgb(0 0 0 / 35%);
    inset: 0;
    position: fixed;
    z-index: 299;
  }
  :global(.sidebar-panel) {
    bottom: 0;
    box-shadow: var(--tk-shadow-pop);
    left: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    position: fixed;
    top: 0;
    width: min(280px, 84vw);
    z-index: 300;
  }
  :global(.sidebar-panel) > .sidebar {
    min-height: 100%;
  }
</style>
