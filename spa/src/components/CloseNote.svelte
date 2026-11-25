<script lang="ts">
  // What a comment on a project document was closed with (TCK-qg4r).
  import type { CommentRow } from "../api/types.ts";
  import { absoluteStamp } from "../lib/questions.ts";

  let { row }: { row: CommentRow } = $props();

  const closed = $derived(
    [row.closed_by, row.closed_at ? absoluteStamp(row.closed_at) : undefined].filter((part) => part).join(" · "),
  );
</script>

<p data-testid="comment-note" title={closed}><b>Note</b> {row.note}</p>

<style>
  p {
    border-left: 3px solid var(--tk-comment);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    overflow-wrap: anywhere;
    padding-left: var(--tk-space-2);
  }
  b {
    color: var(--tk-text-muted);
    font-weight: 600;
  }
</style>
