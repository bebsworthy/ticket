<script lang="ts">
  // The "?" of the find field (TCK-yj16): the table of the query's keys.
  import { Popover } from "bits-ui";
  import { QUERY_KEYS, QUERY_TIME } from "../lib/query.ts";

  const examples = ["is:ready assignee:none", "under:rzaz status:done -has:report", 'theme:core "login page"'];
</script>

<span class="query-help">
  <Popover.Root>
    <Popover.Trigger
      type="button"
      class="query-help-trigger"
      data-testid="query-help"
      aria-label="Query keys"
      title="What the field understands besides words">?</Popover.Trigger
    >
    <Popover.Content
      class="query-help-panel"
      data-testid="query-help-panel"
      aria-label="Query keys"
      align="start"
      sideOffset={6}
      collisionPadding={8}
    >
      <p>
        Words alone find titles and IDs. With a <code>key:value</code> it is a query: words then search the whole
        ticket, and every term must hold. A space is AND, a comma is OR, a leading <code>-</code> is NOT; a value with a
        space goes in quotes.
      </p>
      <ul class="examples" aria-label="Examples">
        {#each examples as example (example)}<li><code>{example}</code></li>{/each}
      </ul>
      <table>
        <thead>
          <tr><th scope="col">Key</th><th scope="col">Keeps tickets …</th></tr>
        </thead>
        <tbody>
          {#each QUERY_KEYS as key (key.name)}
            <tr>
              <th scope="row"><code>{key.name}:</code></th>
              <td>{key.keeps} <span class="values">{key.values}</span></td>
            </tr>
          {/each}
        </tbody>
      </table>
      <p class="values">A time: {QUERY_TIME}. An ID may be the start of one.</p>
    </Popover.Content>
  </Popover.Root>
</span>

<style>
  .query-help :global(.query-help-trigger) {
    background: none;
    border: 0;
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    height: 24px;
    line-height: 1;
    padding: 0;
    position: absolute;
    right: 3px;
    top: 50%;
    transform: translateY(-50%);
    width: 24px;
  }
  .query-help :global(.query-help-trigger:hover),
  .query-help :global(.query-help-trigger[data-state="open"]) {
    background: var(--tk-bg);
    color: var(--tk-text);
  }
  :global(.query-help-panel) {
    background: var(--tk-surface-raised);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    box-shadow: var(--tk-shadow-pop);
    box-sizing: border-box;
    font-size: var(--tk-font-size-sm);
    max-height: min(36rem, var(--bits-popover-content-available-height, 80vh));
    max-width: calc(100vw - 16px);
    overflow-y: auto;
    padding: var(--tk-space-3);
    width: 34rem;
    z-index: 30;
  }
  :global(.query-help-panel) p {
    margin: 0;
  }
  .examples {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1) var(--tk-space-3);
    list-style: none;
    margin: var(--tk-space-2) 0;
    padding: 0;
  }
  :global(.query-help-panel) code {
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
  }
  table {
    border-collapse: collapse;
    margin-bottom: var(--tk-space-2);
    width: 100%;
  }
  th,
  td {
    border-top: 1px solid var(--tk-border);
    padding: 3px var(--tk-space-2) 3px 0;
    text-align: left;
    vertical-align: baseline;
  }
  thead th {
    border-top: 0;
    color: var(--tk-text-muted);
    font-weight: 500;
  }
  tbody th {
    font-weight: 500;
    white-space: nowrap;
  }
  .values {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
  }
</style>
