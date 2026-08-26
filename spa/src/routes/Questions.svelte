<script lang="ts">
  // Open-questions inbox route (/:code/q) — the human's answering surface
  // (TCK-0027): every open + answered question across the project in ONE
  // call (GET /api/questions — the server-side join with ticket id +
  // title), oldest first. Each row deep-links into the ticket's Questions
  // tab with a focus pulse (`?tab=questions&focus=<qid>`); the nav's
  // "Q N" badge (App) rides the same route's open-status count. Question
  // SSE events invalidate the /api/questions family, so the inbox and the
  // badge stay live across tabs and CLI subprocesses.
  import { questionsInbox } from "../api/questions.ts";
  import { useQuery, projectKey } from "../state/queries.svelte.ts";
  import { ageOf, detailFocusLink, inboxExcerpt } from "../lib/questions.ts";
  import type { QuestionInboxData } from "../api/types.ts";

  let { code }: { code: string } = $props();

  const inbox = useQuery<QuestionInboxData>(
    projectKey(code, "/api/questions?status=open&status=answered"),
    () => questionsInbox(["open", "answered"]),
  );

  $effect(() => {
    inbox.mounted = true;
    return () => {
      inbox.mounted = false;
    };
  });
</script>

<section class="inbox" data-testid="questions-inbox">
  <h1>{code} questions</h1>
  <p class="note">the agent's decisions land here — approve, answer, and the loop closes itself</p>
  {#if inbox.error && !inbox.data}
    <p class="error" data-testid="inbox-error">{(inbox.error as Error).message}</p>
  {:else if inbox.loading && !inbox.data}
    <p data-testid="inbox-loading">loading…</p>
  {:else if (inbox.data?.rows ?? []).length === 0}
    <div class="empty" data-testid="inbox-empty">
      <!-- The spec's empty state, VERBATIM — it teaches the loop. -->
      <p>
        No open questions. When your coding agent needs a decision, it runs
        <code>ticket task &lt;ID&gt; question add</code> — questions land here, you approve a
        suggestion or write an answer, and the agent picks it up with
        <code>ticket task &lt;ID&gt; question list --status answered</code>.
      </p>
    </div>
  {:else}
    <ul data-testid="inbox-list">
      {#each inbox.data?.rows ?? [] as row (row.id)}
        <li data-testid="inbox-row" data-qid={row.id} data-status={row.status}>
          <a
            data-testid="inbox-row-link"
            href={detailFocusLink(code, row.ticket, row.id)}
            class:answered={row.status === "answered"}
          >
            <span class="qid mono">{row.id}</span>
            <span class="ticket mono">{row.ticket}</span>
            <span class="title">{row.ticket_title}</span>
            {#if row.ticket_deleted}
              <span class="deleted-chip" data-testid="inbox-deleted-chip">deleted</span>
            {/if}
            <span class="status" data-status={row.status}>{row.status}</span>
            <span class="age" title={row.date}>{ageOf(row.date)}</span>
          </a>
          <p class="excerpt" data-testid="inbox-excerpt">{inboxExcerpt(row.question)}</p>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  h1 {
    font-size: var(--tk-font-size-lg);
    margin: 0 0 var(--tk-space-2);
  }
  .note {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 var(--tk-space-4);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  a {
    align-items: baseline;
    color: var(--tk-text);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
    text-decoration: none;
  }
  a:hover .title {
    text-decoration: underline;
  }
  a.answered {
    opacity: 0.8;
  }
  .qid {
    color: var(--tk-text);
  }
  .ticket {
    color: var(--tk-accent);
  }
  .title {
    flex: 1;
  }
  .status[data-status="open"] {
    color: var(--tk-status-doing);
  }
  .status[data-status="answered"] {
    color: var(--tk-status-done);
  }
  .deleted-chip {
    border: 1px solid var(--tk-danger);
    border-radius: 999px;
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    padding: 0 var(--tk-space-2);
  }
  .age {
    color: var(--tk-text-muted);
  }
  .excerpt {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .empty {
    border: 1px dashed var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-4);
  }
  .empty p {
    margin: 0;
  }
  .empty code {
    font-family: var(--tk-font-mono);
    overflow-wrap: anywhere;
  }
  .error {
    color: var(--tk-danger);
  }
</style>
