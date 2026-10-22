<script lang="ts">
  // The app shell (TCK-0023): owns the three cross-cutting concerns the
  // routes share — the active project context (X-Ticket-Project), the SSE
  // feed lifecycle (one ProjectFeed, restarted on project switch), and the
  // fallback/sync banners (TCK-0021 client contract). Below the header it
  // switches on the parsed route; `{#key route}` remounts on every
  // navigation (route objects are fresh per change), so per-route query
  // keys are always created with the current params.
  import { router } from "./lib/router.svelte.ts";
  import { ProjectFeed } from "./events/feed.svelte.ts";
  import ProjectSwitcher from "./components/ProjectSwitcher.svelte";
  import QuestionsBadge from "./components/QuestionsBadge.svelte";
  import CommandPalette from "./components/CommandPalette.svelte";
  import ShortcutHelp from "./components/ShortcutHelp.svelte";
  import ThemeToggle from "./components/ThemeToggle.svelte";
  import { requestNewTicket } from "./lib/newTicket.svelte.ts";
  import { togglePalette } from "./lib/palette.svelte.ts";
  import { help } from "./lib/help.svelte.ts";
  import Root from "./routes/Root.svelte";
  import Board from "./routes/Board.svelte";
  import Detail from "./routes/Detail.svelte";
  import Themes from "./routes/Themes.svelte";
  import Questions from "./routes/Questions.svelte";

  const route = $derived(router.route);
  const code = $derived(
    route.name === "root" || route.name === "notfound" ? null : route.code,
  );

  const feed = new ProjectFeed();

  // Feed mount-tracking follows the route (board/detail/themes/questions
  // carry `code`; root/notfound have none — the picker decides there). The
  // nav badge's project-scoped query lives in QuestionsBadge, remounted
  // per project (`{#key code}`) so each project owns its cache entry
  // (GATE-3 warm-switch hardening — projectKey'd entries).
  $effect(() => {
    const active = code;
    if (active === null) feed.stop();
    else feed.start(active);
  });

  // Shell teardown (tests) — the unmount-side feed stop.
  $effect(() => () => feed.stop());

  function nav(path: string): void {
    router.go(path);
  }

  // G2 (TCK-0034): the shell-level keys — ⌘K palette, `?` help sheet.
  // Typing targets win everywhere; view-local bindings (j/k, /, digits)
  // stay owned by the Board so they can never double-handle.
  function onShellKeydown(event: KeyboardEvent): void {
    if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "k") {
      event.preventDefault();
      togglePalette();
      return;
    }
    if (event.key !== "?" || event.metaKey || event.ctrlKey || event.altKey) return;
    const el = event.target as Element | null;
    if (el?.closest("input, textarea, select, [contenteditable]")) return;
    event.preventDefault();
    help.open = true;
  }
</script>

<svelte:window onkeydown={onShellKeydown} />

<div class="app">
  <header class="top">
    {#if code}
      <ProjectSwitcher {code} />
      <div class="right">
        <!-- G1 (TCK-0033): creation lives on every project page — press
             from any view; the board receives the request and opens the
             composer. -->
        <button
          type="button"
          class="tk-btn tk-btn-primary"
          data-testid="nav-new-ticket"
          onclick={() => {
            if (route.name !== "board") router.go(`/${code}`);
            requestNewTicket();
          }}
        >
          + New
        </button>
        <nav class="nav" aria-label="views">
          <!-- board · themes · questions (ThemeToggle sits OUTSIDE this
               group — nav semantics stay view-only). TCK-0099: a ticket
               detail lives under the board, so Board stays active there. -->
        <button
          type="button"
          class="tk-btn tk-btn-ghost link"
          class:active={route.name === "board" || route.name === "detail"}
          aria-current={route.name === "board" || route.name === "detail" ? "page" : undefined}
          data-testid="nav-board"
          onclick={() => nav(`/${code}`)}
        >
          Board
        </button>
        <button
          type="button"
          class="tk-btn tk-btn-ghost link"
          class:active={route.name === "themes"}
          data-testid="nav-themes"
          onclick={() => nav(`/${code}/themes`)}
        >
          Themes
        </button>
        <button
          type="button"
          class="tk-btn tk-btn-ghost link"
          class:active={route.name === "questions"}
          data-testid="nav-questions"
          onclick={() => nav(`/${code}/q`)}
        >
          Questions
          {#if code}
            {#key code}
              <QuestionsBadge {code} />
            {/key}
          {/if}
        </button>
        </nav>
        <ThemeToggle />
        <!-- TCK-0078 (q-000016): ⌘K and `?` are keyboard-only openers, so on
             touch devices both surfaces were unreachable. Coarse-pointer
             devices get visible entries; desktop (fine pointer) keeps the
             keyboard-first chrome (the buttons are display:none there). -->
        <button
          type="button"
          class="tk-btn tk-btn-ghost coarse"
          data-testid="nav-palette"
          aria-label="command palette"
          onclick={togglePalette}
        >
          Jump
        </button>
        <button
          type="button"
          class="tk-btn tk-btn-ghost coarse"
          data-testid="nav-help"
          aria-label="keyboard shortcuts"
          onclick={() => (help.open = true)}
        >
          ?
        </button>
      </div>
    {/if}
  </header>

  {#if feed.paused}
    <p class="banner warn" data-testid="feed-paused">
      Live updates paused — refetching on a timer until the stream reconnects
    </p>
  {/if}
  {#if feed.syncNotice}
    <p class="banner sync" data-testid="sync-notice">
      Sync: {feed.syncNotice.conflicts} conflict(s) · {feed.syncNotice.missing} missing ·
      {feed.syncNotice.extra} extra — check a ticket's sync probe or run `ticket sync`
    </p>
  {/if}

  <main class="main">
    {#key route}
      {#if route.name === "root"}
        <Root />
      {:else if route.name === "board"}
        <Board {code} />
      {:else if route.name === "detail"}
        <Detail code={route.code} id={route.id} {feed} />
      {:else if route.name === "themes"}
        <Themes {code} />
      {:else if route.name === "questions"}
        <Questions {code} />
      {:else}
        <section data-testid="notfound">
          <h1 class="tk-page-title">Not found</h1>
          <p>{route.path}</p>
        </section>
      {/if}
    {/key}
  </main>

  {#if code}
    <CommandPalette {code} />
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
    justify-content: space-between;
    /* TCK-0078 (F13): with viewport-fit=cover the shell hugs the notch —
       the header carries the top inset; env() is 0 everywhere it doesn't
       apply. */
    padding: calc(var(--tk-space-2) + env(safe-area-inset-top, 0px))
      calc(var(--tk-space-4) + env(safe-area-inset-right, 0px)) var(--tk-space-2)
      calc(var(--tk-space-4) + env(safe-area-inset-left, 0px));
  }
  /* TCK-0078 (F2): under a phone-width viewport the header wraps — the
      switcher takes the first row, the action/nav row sits below, so nav
      and the theme toggle are never clipped off-screen. */
  @media (max-width: 48rem) {
    .top {
      flex-wrap: wrap;
      row-gap: var(--tk-space-2);
    }
    .top :global(.switcher) {
      flex: 1 1 100%;
    }
    .right {
      flex: 1 1 auto;
      flex-wrap: wrap;
    }
  }
  /* TCK-0078 (q-000016): the palette/help entries render on coarse
     pointers only — desktop's chrome is unchanged. */
  .coarse {
    display: none;
  }
  @media (pointer: coarse) {
    .coarse {
      display: inline-flex; /* the .tk-btn box (TCK-0101) */
    }
  }
  .nav {
    display: flex;
    gap: var(--tk-space-2);
  }
  .right {
    align-items: center;
    display: flex;
    gap: var(--tk-space-3);
  }
  /* TCK-0101: the header's buttons are .tk-btn variants (tokens.css) at
     the shell's tighter 8px inline padding — the phone-width header keeps
     its two-row wrap (TCK-0078 F2). */
  .right .tk-btn {
    padding-left: var(--tk-space-2);
    padding-right: var(--tk-space-2);
  }
  /* The nav links are ghost buttons; the active view wears the secondary
     skin so "where am I" stays legible. */
  .link.active {
    background: var(--tk-surface);
    border-color: var(--tk-border);
    color: var(--tk-text);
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
