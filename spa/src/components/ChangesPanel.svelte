<script lang="ts" module>
  export const CHANGES_PANEL_ID = "changes-panel";
</script>

<script lang="ts">
  // "Since your last visit" (TCK-sscm): what others did since the reader last
  // pressed "Mark as seen". Only that press moves the mark, and only for the
  // list on screen: if something came in meanwhile the server refuses, and
  // the panel shows the new list instead.
  import { ApiError } from "../api/envelope.ts";
  import { changesSeen } from "../api/changes.ts";
  import type { ChangesData } from "../api/types.ts";
  import { actorText } from "../lib/actor.ts";
  import { GROUP_CAP, type ShownChanges } from "../lib/changes.ts";
  import { absoluteStamp, ageAgo } from "../lib/questions.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { currentTime } from "../state/now.svelte.ts";
  import { projectKey, refetch } from "../state/queries.svelte.ts";

  let {
    code,
    data,
    shown,
    onseen,
  }: { code: string; data: ChangesData; shown: ShownChanges; onseen: () => void } = $props();

  let pending = $state(false);
  let problem = $state<string | null>(null);

  async function seen(): Promise<void> {
    if (pending) return;
    pending = true;
    problem = null;
    try {
      await changesSeen(data.token, code);
      onseen();
    } catch (cause) {
      problem =
        cause instanceof ApiError && cause.code === "conflict"
          ? "Something changed in the meantime. The list is up to date now."
          : cause instanceof Error
            ? cause.message
            : String(cause);
    } finally {
      pending = false;
      void refetch(projectKey(code, "/api/changes"));
    }
  }

  function open(event: MouseEvent, href: string): void {
    if (!isPlainClick(event)) return; // ⌘/ctrl/middle: the href's new tab
    event.preventDefault();
    router.go(href);
  }

  const count = (n: number, noun: string): string => `${n} ${noun}${n === 1 ? "" : "s"}`;
</script>

<div class="changes" id={CHANGES_PANEL_ID} role="region" aria-labelledby="changes-heading" data-testid="changes-panel">
  <div class="head">
    <h2 id="changes-heading">Since your last visit</h2>
    <span class="muted" title={absoluteStamp(data.since.at)}>{ageAgo(data.since.at, currentTime())}</span>
    {#if data.total > 0}
      <button
        type="button"
        class="tk-btn tk-btn-secondary tk-btn-sm seen"
        data-testid="changes-seen"
        title="Clear this list; the next one starts now"
        disabled={pending}
        onclick={() => void seen()}>Mark as seen</button
      >
    {/if}
  </div>
  {#if problem}<p class="problem" role="alert" data-testid="changes-problem">{problem}</p>{/if}
  <div class="groups">
    {#each shown.groups as group (group.key)}
      <div class="group" data-testid="changes-group" data-group={group.key}>
        <h3>{group.heading} <span class="muted">{group.lines.length}</span></h3>
        <ul>
          {#each group.lines.slice(0, GROUP_CAP) as line (line.key)}
            <li data-testid="changes-row" data-id={line.key}>
              {#snippet body()}
                <span class="id">{line.ticket}</span>
                <span class="text">{line.text}</span>
              {/snippet}
              <span class="main">
                {#if line.href !== null}
                  {@const href = line.href}
                  <a {href} onclick={(event) => open(event, href)}>{@render body()}</a>
                {:else}
                  <span class="gone">{@render body()}</span>
                {/if}
                {#if line.note}<span class="note">{line.note}</span>{/if}
                <span class="muted who" title={line.at === null ? undefined : absoluteStamp(line.at)}
                  >{[line.at === null ? "" : ageAgo(line.at, currentTime()), actorText(line.by, true)]
                    .filter(Boolean)
                    .join(" · ")}</span
                >
              </span>
              {#each line.detail as detail, index (index)}
                <span class="detail">{detail}</span>
              {/each}
            </li>
          {/each}
        </ul>
        {#if group.lines.length > GROUP_CAP}
          <p class="muted more">and {group.lines.length - GROUP_CAP} more</p>
        {/if}
      </div>
    {:else}
      <p class="muted" data-testid="changes-none">
        {shown.own > 0 ? "Nothing new from others." : "Nothing has changed."}
      </p>
    {/each}
  </div>
  {#if shown.own > 0}
    <p class="muted own" data-testid="changes-own">Not listed: {count(shown.own, "change")} of your own.</p>
  {/if}
</div>

<style>
  .changes {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex: none;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    padding: var(--tk-space-3);
  }
  .head {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
  }
  h2,
  h3,
  p,
  ul {
    margin: 0;
    padding: 0;
  }
  h2 {
    font-size: var(--tk-font-size);
  }
  h3 {
    font-size: var(--tk-font-size-sm);
    font-weight: 600;
  }
  .seen {
    margin-left: auto;
  }
  .muted {
    color: var(--tk-text-muted);
    font-weight: 400;
  }
  .problem {
    color: var(--tk-danger);
  }
  /* The view below keeps its place: a long list scrolls in here. */
  .groups {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
    max-height: 40vh;
    overflow-y: auto;
  }
  .group ul {
    display: flex;
    flex-direction: column;
    list-style: none;
  }
  li {
    display: flex;
    flex-direction: column;
    padding: 2px 0;
  }
  .main {
    align-items: baseline;
    display: flex;
    gap: var(--tk-space-2);
    min-width: 0;
  }
  .main a,
  .gone {
    color: inherit;
    display: flex;
    gap: var(--tk-space-2);
    min-width: 0;
    text-decoration: none;
  }
  .main a:hover .text {
    text-decoration: underline;
  }
  .id {
    color: var(--tk-text-muted);
    flex: none;
    font-family: var(--tk-font-mono);
  }
  .text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    flex: none;
  }
  .who {
    flex: none;
    margin-left: auto;
    white-space: nowrap;
  }
  .detail {
    color: var(--tk-text-muted);
    overflow: hidden;
    padding-left: var(--tk-space-4);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @media (max-width: 48rem) {
    .main {
      flex-wrap: wrap;
      row-gap: 0;
    }
    .main a,
    .gone {
      flex: 1 1 100%;
    }
    .note {
      padding-left: var(--tk-space-4);
    }
  }
</style>
