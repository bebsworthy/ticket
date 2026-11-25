<script lang="ts">
  // A text's open comments (TCK-0061): opens the first.
  let { count, what, onopen }: { count: number; what: string; onopen: () => void } = $props();

  const noun = $derived(count === 1 ? "thread" : "threads");
</script>

<button
  type="button"
  class="chipbtn"
  data-testid="threads-count"
  title="{count} {noun} on this {what} — click to open the first"
  onclick={onopen}
>
  {count} {noun}
</button>

<style>
  /* The house chip idiom (border + radius + sm font) on a button, hover
     accent like a fact. */
  .chipbtn {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0 var(--tk-space-2);
  }
  .chipbtn:hover {
    border-color: var(--tk-accent);
    color: var(--tk-accent);
  }
</style>
