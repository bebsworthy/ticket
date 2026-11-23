<script lang="ts">
  // The app shell (TCK-0023): owns the three cross-cutting concerns the
  // routes share — the active project context (the API path prefix), the SSE
  // feed lifecycle (one ProjectFeed, restarted on project switch; on `/q`
  // the GlobalFeed instead, TCK-st5d), and the fallback/sync banners
  // (TCK-0021 client contract). Below the header it switches on the parsed
  // route; `{#key route}` remounts on every navigation (route objects are
  // fresh per change), so per-route query keys are always created with the
  // current params.
  import { isPlainClick, navSection, router } from "./lib/router.svelte.ts";
  import { GlobalFeed, ProjectFeed } from "./events/feed.svelte.ts";
  import ProjectSwitcher from "./components/ProjectSwitcher.svelte";
  import QuestionsBadge from "./components/QuestionsBadge.svelte";
  import CommandPalette from "./components/CommandPalette.svelte";
  import ShortcutHelp from "./components/ShortcutHelp.svelte";
  import ThemeToggle from "./components/ThemeToggle.svelte";
  import TicketMark from "./components/TicketMark.svelte";
  import { requestNewTicket } from "./lib/newTicket.svelte.ts";
  import { togglePalette } from "./lib/palette.svelte.ts";
  import { help } from "./lib/help.svelte.ts";
  import Root from "./routes/Root.svelte";
  import Board from "./routes/Board.svelte";
  import Detail from "./routes/Detail.svelte";
  import Themes from "./routes/Themes.svelte";
  import Questions from "./routes/Questions.svelte";
  import AllQuestions from "./routes/AllQuestions.svelte";
  import QuestionPage from "./routes/QuestionPage.svelte";
  import History from "./routes/History.svelte";
  import Plan from "./routes/Plan.svelte";

  const route = $derived(router.route);
  // The shell's project: every project route, plus a 404 under a
  // shortcode-shaped first segment (TCK-0100 — the not-found page renders
  // inside that project's shell with its nav and a way back).
  const code = $derived(route.name === "root" || route.name === "inbox" ? null : route.code);
  /** The cross-project inbox: a shell with no project (TCK-st5d). */
  const everyProject = $derived(route.name === "inbox");
  // The feed follows REAL project routes only (a 404's code may name no
  // project — a stream to it would only ever report "paused").
  const feedCode = $derived(route.name === "notfound" ? null : code);
  const section = $derived(navSection(route));

  const feed = new ProjectFeed();
  const globalFeed = new GlobalFeed();

  // Feed mount-tracking follows the route (board/detail/themes/questions
  // carry `code`; root/notfound have none — the picker decides there). The
  // nav badge's project-scoped query lives in QuestionsBadge, remounted
  // per project (`{#key code}`) so each project owns its cache entry
  // (GATE-3 warm-switch hardening — projectKey'd entries).
  $effect(() => {
    const active = feedCode;
    if (active === null) feed.stop();
    else feed.start(active);
  });
  $effect(() => {
    if (everyProject) globalFeed.start();
    else globalFeed.stop();
  });

  // Shell teardown (tests) — the unmount-side feed stop.
  $effect(() => () => {
    feed.stop();
    globalFeed.stop();
  });

  // TCK-0100: the phone header's menu (nav + search + help + theme behind
  // one button). Any navigation closes it.
  let menuOpen = $state(false);
  $effect(() => {
    void route;
    menuOpen = false;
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

  /** TCK-r08t: the picker itself, whichever project the server booted in. */
  function followToPicker(event: MouseEvent): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.goToPicker();
  }

  function openPalette(): void {
    menuOpen = false;
    togglePalette();
  }

  function openHelp(): void {
    menuOpen = false;
    help.open = true;
  }

  /** Outside press closes the phone menu (the header itself is inside). */
  function onShellPointerdown(event: PointerEvent): void {
    if (!menuOpen) return;
    if ((event.target as Element | null)?.closest?.("header.top")) return;
    menuOpen = false;
  }

  // G2 (TCK-0034): the shell-level keys — ⌘K palette, `?` help sheet.
  // Typing targets win everywhere; view-local bindings (j/k, /, digits)
  // stay owned by the Board so they can never double-handle.
  function onShellKeydown(event: KeyboardEvent): void {
    if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "k") {
      event.preventDefault();
      menuOpen = false;
      togglePalette();
      return;
    }
    if (event.key === "Escape" && menuOpen) {
      // TCK-7v8m: consumed — a view's own Esc (the question page's "back
      // to the inbox") must not also fire.
      event.preventDefault();
      menuOpen = false;
      return;
    }
    if (event.key !== "?" || event.metaKey || event.ctrlKey || event.altKey) return;
    const el = event.target as Element | null;
    if (el?.closest("input, textarea, select, [contenteditable]")) return;
    event.preventDefault();
    help.open = true;
  }
</script>

<svelte:window onkeydown={onShellKeydown} onpointerdown={onShellPointerdown} />

<div class="app">
  {#if code || everyProject}
    <header class="top">
      <a class="home" href="/" aria-label="All projects" title="All projects" data-testid="nav-home" onclick={followToPicker}>
        <TicketMark size={22} />
      </a>
      <ProjectSwitcher {code} />
      <!-- TCK-0100: ONE tab style for the views (links — ⌘-click opens a
           new tab), the tools on the right, `+ New` the single primary
           button. At phone width everything but the switcher, `+ New` and
           the menu button folds into the #shell-menu panel. -->
      <div class="menu" class:open={menuOpen} id="shell-menu" data-testid="shell-menu">
        {#if code}
          <nav class="tabs" aria-label="Views">
            <a
              class="tab"
              class:active={section === "board"}
              href={`/${code}`}
              aria-current={section === "board" ? "page" : undefined}
              data-testid="nav-board"
              onclick={(event) => follow(event, `/${code}`)}
            >
              Board
            </a>
            <a
              class="tab"
              class:active={section === "themes"}
              href={`/${code}/themes`}
              aria-current={section === "themes" ? "page" : undefined}
              data-testid="nav-themes"
              onclick={(event) => follow(event, `/${code}/themes`)}
            >
              Themes
            </a>
            <a
              class="tab"
              class:active={section === "questions"}
              href={`/${code}/q`}
              aria-current={section === "questions" ? "page" : undefined}
              data-testid="nav-questions"
              onclick={(event) => follow(event, `/${code}/q`)}
            >
              Questions
              {#key code}
                <QuestionsBadge {code} />
              {/key}
            </a>
            <a
              class="tab"
              class:active={section === "history"}
              href={`/${code}/history`}
              aria-current={section === "history" ? "page" : undefined}
              data-testid="nav-history"
              onclick={(event) => follow(event, `/${code}/history`)}
            >
              History
            </a>
            <a
              class="tab"
              class:active={section === "plan"}
              href={`/${code}/plan`}
              aria-current={section === "plan" ? "page" : undefined}
              data-testid="nav-plan"
              onclick={(event) => follow(event, `/${code}/plan`)}
            >
              Plan
            </a>
          </nav>
        {/if}
        <div class="tools">
          <!-- TCK-0100: the palette and the shortcut sheet are visible
               everywhere now (TCK-0078 showed them on coarse pointers
               only, so desktop had no visible search entry). -->
          <button
            type="button"
            class="tk-btn tk-btn-secondary search"
            data-testid="nav-palette"
            aria-label="Search and commands"
            aria-keyshortcuts="Meta+K Control+K"
            onclick={openPalette}
          >
            <span>Search</span>
            <kbd>{paletteKeys}</kbd>
          </button>
          <button
            type="button"
            class="tk-btn tk-btn-ghost"
            data-testid="nav-help"
            aria-label="Keyboard shortcuts"
            title="Keyboard shortcuts (?)"
            onclick={openHelp}
          >
            ?
          </button>
          <ThemeToggle />
        </div>
      </div>
      <!-- G1 (TCK-0033): creation lives on every project page — press
           from any view; the board receives the request and opens the
           composer. -->
      {#if code}
        <button
          type="button"
          class="tk-btn tk-btn-primary new"
          data-testid="nav-new-ticket"
          onclick={() => {
            if (route.name !== "board") router.go(`/${code}`);
            requestNewTicket();
          }}
        >
          + New
        </button>
      {/if}
      <button
        type="button"
        class="tk-btn tk-btn-ghost menu-toggle"
        data-testid="nav-menu"
        aria-label="Menu"
        aria-expanded={menuOpen}
        aria-controls="shell-menu"
        onclick={() => (menuOpen = !menuOpen)}
      >
        <span aria-hidden="true">{menuOpen ? "✕" : "☰"}</span>
      </button>
    </header>
  {/if}

  {#if feed.paused || globalFeed.paused}
    <p class="banner warn" data-testid="feed-paused">
      Live updates paused — refetching on a timer until the stream reconnects
    </p>
  {/if}
  {#if feed.syncNotice && !everyProject}
    <p class="banner sync" data-testid="sync-notice">
      Sync: {feed.syncNotice.conflicts} conflict(s) · {feed.syncNotice.missing} missing ·
      {feed.syncNotice.extra} extra — check a ticket's sync probe or run `ticket sync`
    </p>
  {/if}

  <main class="main">
    {#key route}
      {#if route.name === "root"}
        <Root />
      {:else if route.name === "inbox"}
        <AllQuestions />
      {:else if route.name === "board"}
        <Board code={route.code} {feed} />
      {:else if route.name === "detail"}
        <Detail code={route.code} id={route.id} {feed} />
      {:else if route.name === "themes"}
        <Themes code={route.code} />
      {:else if route.name === "questions"}
        <Questions code={route.code} {feed} />
      {:else if route.name === "question"}
        <QuestionPage code={route.code} qid={route.qid} {feed} />
      {:else if route.name === "history"}
        <History code={route.code} {feed} />
      {:else if route.name === "plan"}
        <Plan code={route.code} />
      {:else}
        <!-- TCK-0100: the 404 lives inside the shell (nav above) and
             always offers a way back. -->
        <section class="notfound" data-testid="notfound">
          <h1 class="tk-page-title">Page not found</h1>
          <p class="muted">Nothing lives at <code>{route.path}</code>.</p>
          {#if route.code}
            <a
              class="tk-btn tk-btn-secondary"
              href={`/${route.code}`}
              data-testid="notfound-back"
              onclick={(event) => follow(event, `/${route.code}`)}
            >
              Back to the {route.code} board
            </a>
          {:else}
            <a class="tk-btn tk-btn-secondary" href="/" data-testid="notfound-back" onclick={followToPicker}>
              Pick a project
            </a>
          {/if}
        </section>
      {/if}
    {/key}
  </main>

  {#if code || everyProject}
    {#key code}
      <CommandPalette {code} />
    {/key}
    <ShortcutHelp />
  {/if}
</div>

<style>
  .app {
    display: flex;
    flex-direction: column;
    min-height: 100vh;
  }
  .top {
    align-items: center;
    border-bottom: 1px solid var(--tk-border);
    display: flex;
    gap: var(--tk-space-4);
    position: relative; /* the phone menu panel anchors here */
    /* TCK-0078 (F13): with viewport-fit=cover the shell hugs the notch —
       the header carries the top inset; env() is 0 everywhere it doesn't
       apply. */
    padding: calc(var(--tk-space-2) + env(safe-area-inset-top, 0px))
      calc(var(--tk-space-4) + env(safe-area-inset-right, 0px)) var(--tk-space-2)
      calc(var(--tk-space-4) + env(safe-area-inset-left, 0px));
  }
  .home {
    align-items: center;
    border-radius: var(--tk-radius);
    display: inline-flex;
    justify-content: flex-start;
    /* A bigger target than the mark, which keeps its place. */
    margin: calc(-1 * var(--tk-space-1));
    padding: var(--tk-space-1);
  }
  @media (pointer: coarse) {
    .home {
      min-height: 2.25rem;
      min-width: 2.25rem;
    }
  }
  .menu {
    align-items: center;
    display: flex;
    flex: 1;
    gap: var(--tk-space-4);
    justify-content: space-between;
    min-width: 0;
  }
  /* TCK-0100: one tab style — muted text, the active view in full ink
     with an accent underline that sits on the header's bottom border. */
  .tabs {
    align-self: stretch;
    display: flex;
    gap: var(--tk-space-1);
  }
  .tab {
    align-items: center;
    border-bottom: 2px solid transparent;
    color: var(--tk-text-muted);
    display: inline-flex;
    font-size: var(--tk-font-size-sm);
    margin-bottom: calc(-1 * var(--tk-space-2) - 1px);
    padding: 0 var(--tk-space-2);
    text-decoration: none;
    white-space: nowrap;
  }
  .tab:hover {
    color: var(--tk-text);
  }
  .tab.active {
    border-bottom-color: var(--tk-accent);
    color: var(--tk-text);
    font-weight: 600;
  }
  .tools {
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
    margin-left: auto; /* `/q` has no tabs before it */
  }
  /* The palette opener reads as a search field: label left, key hint right. */
  .search {
    color: var(--tk-text-muted);
    justify-content: space-between;
    min-width: 10rem;
  }
  .search kbd {
    border: 1px solid var(--tk-border);
    border-radius: 4px;
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
    padding: 0 var(--tk-space-1);
  }
  @media (pointer: coarse) {
    .search kbd {
      display: none; /* no keyboard to press it on */
    }
  }
  /* TCK-r08t: just above phone width the mark's place comes out of the
     search field. */
  @media (max-width: 60rem) {
    .search {
      min-width: 0;
    }
  }
  .menu-toggle {
    display: none;
    font-size: var(--tk-font-size);
  }
  /* TCK-0100 (TCK-0078's 48rem breakpoint): at phone width the header is
     ONE row — switcher · + New · menu — and the nav, search, help, and
     theme choice drop into a panel under it. */
  @media (max-width: 48rem) {
    .top {
      gap: var(--tk-space-2);
    }
    .top :global(.switcher) {
      flex: 1 1 auto;
      min-width: 0;
    }
    .menu-toggle {
      display: inline-flex;
    }
    .menu {
      align-items: stretch;
      background: var(--tk-surface-raised);
      border-bottom: 1px solid var(--tk-border);
      box-shadow: var(--tk-shadow-pop);
      display: none;
      flex-direction: column;
      gap: var(--tk-space-3);
      left: 0;
      padding: var(--tk-space-2) calc(var(--tk-space-4) + env(safe-area-inset-right, 0px))
        var(--tk-space-3) calc(var(--tk-space-4) + env(safe-area-inset-left, 0px));
      position: absolute;
      right: 0;
      top: 100%;
      z-index: 250;
    }
    .menu.open {
      display: flex;
    }
    .tabs {
      flex-direction: column;
    }
    .tab {
      border-bottom: none;
      border-left: 2px solid transparent;
      font-size: var(--tk-font-size);
      margin: 0;
      padding: var(--tk-space-2) var(--tk-space-3);
    }
    .tab.active {
      border-left-color: var(--tk-accent);
    }
    .tools {
      flex-wrap: wrap;
      margin-left: 0;
    }
    .search {
      flex: 1;
    }
  }
  .notfound {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--tk-space-3);
  }
  .notfound p {
    margin: 0;
  }
  .notfound a {
    text-decoration: none; /* a link styled as a button */
  }
  .notfound code {
    font-family: var(--tk-font-mono);
    overflow-wrap: anywhere;
  }
  .muted {
    color: var(--tk-text-muted);
  }
  .banner {
    font-size: var(--tk-font-size-sm);
    margin: 0;
    padding: var(--tk-space-2) var(--tk-space-4);
  }
  .banner.warn {
    background: color-mix(in srgb, var(--tk-status-doing) 12%, transparent);
    border-bottom: 1px solid var(--tk-status-doing);
    color: var(--tk-status-doing-ink);
  }
  .banner.sync {
    background: color-mix(in srgb, var(--tk-danger) 8%, transparent);
    border-bottom: 1px solid var(--tk-danger);
    color: var(--tk-danger);
  }
  .main {
    flex: 1;
    margin: 0 auto;
    max-width: 100rem;
    padding: var(--tk-space-4);
    width: 100%;
  }
</style>
