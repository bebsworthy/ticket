<script lang="ts">
  // NothingToDecide (TCK-t8a2) — the To decide tab's empty state, shared by
  // the inbox and the question page's end of the walk (mockup section 7):
  // "✓ Nothing to decide <where>", the Waiting on agent count with a
  // `Show waiting on agent` button when there is one, and the reassurance
  // line. `children` adds a host's own lines (the inbox's loop-teaching
  // sentence on a project with no questions, the page's last decision).
  import type { Snippet } from "svelte";

  let {
    where,
    waiting,
    onshowwaiting,
    children,
    testid = "nothing-to-decide",
  }: {
    /** "in TCK", "anywhere", … */
    where: string;
    /** The Waiting on agent count. */
    waiting: number;
    onshowwaiting?: () => void;
    children?: Snippet;
    testid?: string;
  } = $props();
</script>

<div class="empty" data-testid={testid} role="status">
  <div class="big" aria-hidden="true">✓</div>
  <b>Nothing to decide {where}</b>
  {@render children?.()}
  <span class="muted">
    {#if waiting > 0}
      <span data-testid="nothing-waiting">{waiting} question{waiting === 1 ? " is" : "s are"} waiting on the agent.</span>
    {/if}
    New questions appear here as agents ask them.
  </span>
  {#if waiting > 0 && onshowwaiting}
    <button type="button" class="tk-btn tk-btn-ghost linkbtn" data-testid="nothing-show-waiting" onclick={() => onshowwaiting?.()}
      >Show waiting on agent</button
    >
  {/if}
</div>

<style>
  .empty {
    display: grid;
    gap: var(--tk-space-2);
    justify-items: center;
    padding: 48px var(--tk-space-4);
    text-align: center;
  }
  .big {
    color: var(--tk-status-done);
    font-size: 28px;
    line-height: 1;
  }
  .muted {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    max-width: 36rem;
  }
  .linkbtn {
    color: var(--tk-accent);
    padding: 0;
  }
  .linkbtn:hover:not(:disabled) {
    background: none;
    color: var(--tk-accent);
    text-decoration: underline;
  }
</style>
