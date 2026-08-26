<script lang="ts">
  // The app shell (TCK-0023): owns the three cross-cutting concerns the
  // routes share — the active project context (X-Ticket-Project), the SSE
  // feed lifecycle (one ProjectFeed, restarted on project switch), and the
  // fallback/sync banners (TCK-0021 client contract). Below the header it
  // switches on the parsed route; `{#key route}` remounts on every
  // navigation (route objects are fresh per change), so per-route query
  // keys are always created with the current params.
  import { router } from "./lib/router.svelte.ts";
  import { useQuery } from "./state/queries.svelte.ts";
  import { ProjectFeed } from "./events/feed.svelte.ts";
  import { questionsInbox } from "./api/questions.ts";
  import { openQuestionCount } from "./lib/questions.ts";
  import type { QuestionInboxData } from "./api/types.ts";
  import ProjectSwitcher from "./components/ProjectSwitcher.svelte";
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

  // The nav's "Q N" badge (TCK-0027): the project's OPEN question count,
  // one fetch against the inbox route's open-status mode. The key sits in
  // the /api/questions family, so question SSE events refresh it live.
  // The fetch itself carries the route's project header without any
  // effect ordering (api/project.ts derives it from the active route —
  // the cold-load race fix, TCK-0027 Run 2 F2).
  const openQuestions = useQuery<QuestionInboxData>(
    "/api/questions?status=open",
    () => questionsInbox(["open"]),
  );
  const questionBadge = $derived(openQuestionCount(openQuestions.data?.rows ?? []));

  // Feed + badge mount-tracking follow the route (board/detail/themes/
  // questions carry `code`; root/notfound have none — the picker decides
  // there).
  $effect(() => {
    const active = code;
    openQuestions.mounted = active !== null;
    if (active === null) feed.stop();
    else feed.start(active);
  });

  // Shell teardown (tests) — the unmount-side feed stop.
  $effect(() => () => feed.stop());

  function nav(path: string): void {
    router.go(path);
  }
</script>

<div class="app">
  <header class="top">
    {#if code}
      <ProjectSwitcher {code} />
      <nav class="nav" aria-label="views">
        <button
          type="button"
          class="link"
          class:active={route.name === "board"}
          data-testid="nav-board"
          onclick={() => nav(`/${code}`)}
        >
          board
        </button>
        <button
          type="button"
          class="link"
          class:active={route.name === "themes"}
          data-testid="nav-themes"
          onclick={() => nav(`/${code}/themes`)}
        >
          themes
        </button>
        <button
          type="button"
          class="link"
          class:active={route.name === "questions"}
          data-testid="nav-questions"
          onclick={() => nav(`/${code}/q`)}
        >
          questions
          {#if questionBadge > 0}
            <span class="badge" data-testid="nav-questions-badge">Q {questionBadge}</span>
          {/if}
        </button>
      </nav>
    {/if}
  </header>

  {#if feed.paused}
    <p class="banner warn" data-testid="feed-paused">
      live updates paused — refetching on a timer until the stream reconnects
    </p>
  {/if}
  {#if feed.syncNotice}
    <p class="banner sync" data-testid="sync-notice">
      sync: {feed.syncNotice.conflicts} conflict(s) · {feed.syncNotice.missing} missing ·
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
          <h1>not found</h1>
          <p>{route.path}</p>
        </section>
      {/if}
    {/key}
  </main>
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
    padding: var(--tk-space-2) var(--tk-space-4);
  }
  .nav {
    display: flex;
    gap: var(--tk-space-2);
  }
  .link {
    background: none;
    border: none;
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px var(--tk-space-2);
  }
  .link:hover {
    color: var(--tk-text);
  }
  .link.active {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    color: var(--tk-text);
  }
  .badge {
    background: color-mix(in srgb, var(--tk-status-doing) 18%, transparent);
    border: 1px solid var(--tk-status-doing);
    border-radius: 999px;
    color: var(--tk-status-doing);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    margin-left: var(--tk-space-1);
    padding: 0 var(--tk-space-2);
  }
  .banner {
    font-size: var(--tk-font-size-sm);
    margin: 0;
    padding: var(--tk-space-2) var(--tk-space-4);
  }
  .banner.warn {
    background: color-mix(in srgb, var(--tk-status-doing) 12%, transparent);
    border-bottom: 1px solid var(--tk-status-doing);
    color: var(--tk-status-doing);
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
