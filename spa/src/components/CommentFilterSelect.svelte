<script lang="ts">
  // The comments filter (TCK-0099; it was the ambiguous "Show removed"
  // checkbox): cumulative levels. At the end of a toolbar.
  import { COMMENT_FILTERS, type CommentFilter } from "../lib/commentDoc.ts";

  let { value = $bindable() }: { value: CommentFilter } = $props();
</script>

<label class="filter tk-field-label">
  <span class="sr">Comments</span>
  <select
    data-testid="comment-filter"
    aria-label="comments filter"
    {value}
    onchange={(event) => (value = event.currentTarget.value as CommentFilter)}
  >
    {#each COMMENT_FILTERS as option (option.value)}
      <option value={option.value}>{option.label}</option>
    {/each}
  </select>
</label>

<style>
  .filter {
    margin-left: auto;
  }
  select {
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px var(--tk-select-pad-end) 2px var(--tk-space-2);
  }
  .sr {
    height: 1px;
    margin: 0;
    overflow: hidden;
    position: absolute;
    width: 1px;
  }
</style>
