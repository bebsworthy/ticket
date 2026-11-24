<script lang="ts">
  // PeekDrawer (TCK-0111; one component since TCK-srfk) — a ticket in a
  // fixed right-hand drawer over the host, full screen on phones. No
  // backdrop: the host stays live under it. The sticky bar holds `Open
  // full page ↗` and ✕ (Esc is the host's, through lib/peek.svelte.ts);
  // opened from a question (`from`), it leads with `Ticket · opened from
  // <qid>` and the embedded ticket names the question it is deciding.
  // Hosts: the board, the history timeline, the questions inbox and the
  // question page.
  import type { ProjectFeed } from "../events/feed.svelte.ts";
  import { layout } from "../lib/layout.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import Detail from "../routes/Detail.svelte";

  let {
    code,
    id,
    feed,
    onclose,
    onopenticket,
    from,
    testid = "peek",
    label,
    docked = false,
  }: {
    code: string;
    id: string;
    feed: ProjectFeed;
    onclose: () => void;
    /** A ticket reference in the drawer was opened (TCK-ag4w): show it. */
    onopenticket: (id: string) => void;
    /** The question (qid) the drawer was opened from. */
    from?: string;
    /** The drawer's testid; the bar's buttons are `<testid>-full` / `-close`. */
    testid?: string;
    label?: string;
    /** The question surfaces: where the page has the room (`layout.docks`)
     * the drawer takes at most half of it and the host reserves that width
     * (it pushes, never covers, the question); else it overlays as
     * everywhere else. */
    docked?: boolean;
  } = $props();

  const fullHref = $derived(`/${code}/t/${encodeURIComponent(id)}`);
</script>

<aside class="peek" class:docked={docked && layout.docks} data-testid={testid} aria-label={label ?? `Peek ${id}`}>
  <div class="peek-bar">
    {#if from}
      <span class="from" data-testid={`${testid}-from`}
        >Ticket <span class="muted">· opened from <span class="mono">{from}</span></span></span
      >
    {/if}
    <a
      class="tk-btn tk-btn-ghost tk-btn-sm"
      href={fullHref}
      data-testid={`${testid}-full`}
      onclick={(event) => {
        if (!isPlainClick(event)) return;
        event.preventDefault();
        router.go(fullHref);
      }}
    >Open full page ↗</a>
    <button
      type="button"
      class="tk-btn tk-btn-ghost tk-btn-sm"
      data-testid={`${testid}-close`}
      aria-label="Close peek"
      title="Close (Esc)"
      onclick={onclose}
    >✕</button>
  </div>
  {#key id}
    <Detail {code} {id} {feed} embedded {onopenticket} fromQuestion={from} />
  {/key}
</aside>

<style>
  /* A fixed right-hand panel over the host; full screen on phones. */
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
    align-items: center;
    background: var(--tk-bg);
    display: flex;
    gap: var(--tk-space-2);
    justify-content: flex-end;
    padding: var(--tk-space-3) 0;
    position: sticky;
    top: 0;
    z-index: 1;
  }
  .from {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin-right: auto;
    min-width: 0;
  }
  .from .mono {
    font-family: var(--tk-font-mono);
  }
  /* Keep in step with the hosts' reserved inset (QuestionsInbox.svelte,
     QuestionPage.svelte). */
  .peek.docked {
    width: min(44rem, (100vw - var(--shell-side, 0px)) / 2);
  }
  @media (max-width: 48rem) {
    .peek {
      padding: 0 var(--tk-space-4) var(--tk-space-4);
      width: 100vw;
    }
  }
</style>
