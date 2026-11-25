<script lang="ts">
  // The app shell (TCK-0023): owns the three cross-cutting concerns the
  // routes share — the active project context (the API path prefix), the SSE
  // feed lifecycle (one ProjectFeed, restarted on project switch; on `/q`
  // the GlobalFeed instead, TCK-st5d), and the fallback/sync banners
  // (TCK-0021 client contract). Beside the sidebar (TCK-f5at) it switches
  // on the parsed route; `{#key pageKey}` remounts on every navigation (route objects are
  // fresh per change), so per-route query keys are always created with the
  // current params — except between a project's ticket views, whose host
  // keeps the filter row (TCK-jg75), and between its documents, where the
  // tree stays (TCK-k59a).
  import { isPlainClick, router } from "./lib/router.svelte.ts";
  import { GlobalFeed, ProjectFeed } from "./events/feed.svelte.ts";
  import CommandPalette from "./components/CommandPalette.svelte";
  import ShortcutHelp from "./components/ShortcutHelp.svelte";
  import LeaveDialog from "./components/LeaveDialog.svelte";
  import TicketRefMenu from "./components/TicketRefMenu.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import { isTicketView } from "./lib/lastView.ts";
  import { layout } from "./lib/layout.svelte.ts";
  import { togglePalette } from "./lib/palette.svelte.ts";
  import { help } from "./lib/help.svelte.ts";
  import Root from "./routes/Root.svelte";
  import Detail from "./routes/Detail.svelte";
  import Themes from "./routes/Themes.svelte";
  import Activity from "./routes/Activity.svelte";
  import Questions from "./routes/Questions.svelte";
  import AllQuestions from "./routes/AllQuestions.svelte";
  import QuestionPage from "./routes/QuestionPage.svelte";
  import TicketViews from "./routes/TicketViews.svelte";
  import ProjectDocs from "./routes/ProjectDocs.svelte";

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
  /** The picker (`/`) is the only page without the sidebar. */
  const shell = $derived(route.name !== "root");
  layout.load();
  /** Same key = same page component: one for all ticket views, one for all
   * documents. */
  const pageKey = $derived(
    isTicketView(route.name) ? `views:${code}` : route.name === "docs" ? `docs:${code}` : route,
  );

  /** Views exactly as tall as the window: they scroll inside. */
  const fills = $derived(route.name === "board" || route.name === "list" || route.name === "timeline");
  /** Views at least as tall as the window: the page scrolls. */
  const stretches = $derived(route.name === "streams" || route.name === "questions" || route.name === "inbox");

  /** Views that use the whole width and have their own paddings. */
  const bleeds = $derived(route.name === "docs");

  const feed = new ProjectFeed();
  const globalFeed = new GlobalFeed();

  // Feed mount-tracking follows the route (the views/detail/themes/questions
  // carry `code`; root/notfound have none — the picker decides there).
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

  // G2 (TCK-0034): the shell-level keys — ⌘K palette, `?` help sheet,
  // `[` folds the sidebar (TCK-f5at).
  // Typing targets win everywhere; view-local bindings (j/k, /, digits)
  // stay owned by the Board and the filter row, so they can never
  // double-handle.
  function onShellKeydown(event: KeyboardEvent): void {
    if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "k") {
      event.preventDefault();
      layout.panel = false;
      togglePalette();
      return;
    }
    const el = event.target as Element | null;
    if (el?.closest?.("input, textarea, select, [contenteditable]")) return;
    if (event.key === "[" && !layout.phone && shell) {
      // Layouts differ: AZERTY types it as ⌥⇧5, others as AltGr, which is
      // ctrl+alt. Only ctrl or meta on its own makes it another shortcut.
      if ((event.ctrlKey || event.metaKey) && !event.altKey) return;
      if (event.defaultPrevented || el?.closest?.('[data-own-keys], [role="menu"], [role="dialog"]')) return;
      event.preventDefault();
      layout.toggle();
      return;
    }
    if (event.key !== "?" || event.metaKey || event.ctrlKey || event.altKey) return;
    event.preventDefault();
    help.open = true;
  }
</script>

<svelte:window onkeydown={onShellKeydown} />

<div class="app" class:phone={layout.phone} style:--shell-side={`${shell ? layout.side : 0}px`}>
  {#if shell}<Sidebar {code} />{/if}

  <div class="column" class:fill={fills && !layout.phone}>
  {#if feed.paused || globalFeed.paused}
    <p class="banner warn" data-testid="feed-paused">
      Live updates paused — refetching on a timer until the event stream reconnects
    </p>
  {/if}
  {#if feed.syncNotice && !everyProject}
    <p class="banner sync" data-testid="sync-notice">
      Sync: {feed.syncNotice.conflicts} conflict(s) · {feed.syncNotice.missing} missing ·
      {feed.syncNotice.extra} extra — check a ticket's sync probe or run `ticket sync`
    </p>
  {/if}

  <main class="main" class:flexed={fills || stretches || bleeds} class:bleeds>
    {#key pageKey}
      {#if route.name === "root"}
        <Root />
      {:else if route.name === "inbox"}
        <AllQuestions />
      {:else if route.name === "board" || route.name === "list" || route.name === "timeline" || route.name === "streams"}
        <TicketViews code={route.code} view={route.name} {feed} />
      {:else if route.name === "detail"}
        <Detail code={route.code} id={route.id} {feed} />
      {:else if route.name === "themes"}
        <Themes code={route.code} />
      {:else if route.name === "activity"}
        <Activity code={route.code} />
      {:else if route.name === "docs"}
        <ProjectDocs code={route.code} path={route.path} />
      {:else if route.name === "questions"}
        <Questions code={route.code} {feed} />
      {:else if route.name === "question"}
        <QuestionPage code={route.code} qid={route.qid} {feed} />
      {:else if route.name === "notfound"}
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
              Back to {route.code}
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
  </div>

  {#if shell}
    {#key code}
      <CommandPalette {code} />
    {/key}
    <ShortcutHelp />
    <TicketRefMenu />
  {/if}
  {#if router.leaving}<LeaveDialog question={router.leaving.question} />{/if}
</div>

<style>
  .app {
    display: flex;
    min-height: 100vh;
    min-height: 100dvh;
  }
  .app.phone {
    flex-direction: column;
  }
  .column {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  /* dvh (TCK-0078 F6): mobile toolbars make vh lie. At phone width the
     page scrolls naturally. */
  .column.fill {
    height: 100vh;
    height: 100dvh;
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
  .main.flexed {
    display: flex;
    flex-direction: column;
  }
  .main.bleeds {
    max-width: none;
    padding: 0;
  }
  .fill > .main {
    min-height: 0;
  }
</style>
