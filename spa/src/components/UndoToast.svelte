<script lang="ts">
  // UndoToast (TCK-paa6) — the standing undo offer of lib/undo.svelte.ts:
  // `Decided “<label>” on <ticket>` · Undo (u) · a bar that drains over the
  // 8 s window (static under prefers-reduced-motion). The host mounts one
  // per screen and routes `u` to `undo.run()`; `onundone` gets the offer an
  // undo restored, so the host can show that question again (the offer may
  // be another project's: it outlives navigation).
  import { undo, UNDO_MS, type UndoOffer } from "../lib/undo.svelte.ts";

  let { onundone }: { onundone?: (offer: UndoOffer) => void } = $props();

  const offer = $derived(undo.current);
  const message = $derived(
    offer === null
      ? ""
      : offer.kind === "clarify"
        ? `Asked for more context on ${offer.ticket}`
        : `Decided “${offer.label}” on ${offer.ticket}`,
  );

  async function run(): Promise<void> {
    const done = await undo.run();
    if (done !== null) onundone?.(done);
  }
</script>

{#if offer}
  <div class="toast" role="status" data-testid="undo-toast" data-project={offer.project} data-qid={offer.qid}>
    <span class="msg" data-testid="undo-message">{message}</span>
    {#if undo.error}
      <span class="err" data-testid="undo-error">{undo.error}</span>
    {/if}
    <button
      type="button"
      class="tk-btn tk-btn-ghost tk-btn-sm undo"
      data-testid="undo-run"
      disabled={undo.pending}
      onclick={() => void run()}>Undo <kbd>u</kbd></button
    >
    {#key undo.seq}
      <span class="bar" class:paused={undo.error !== null} style:animation-duration={`${UNDO_MS}ms`} aria-hidden="true"></span>
    {/key}
  </div>
{/if}

<style>
  .toast {
    align-items: center;
    background: var(--tk-text);
    border-radius: 8px;
    bottom: var(--tk-space-4);
    box-shadow: var(--tk-shadow-pop);
    color: var(--tk-bg);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
    left: 50%;
    max-width: calc(100% - 2rem);
    overflow: hidden;
    padding: var(--tk-space-2) var(--tk-space-2) var(--tk-space-2) var(--tk-space-3);
    position: fixed;
    transform: translateX(-50%);
    z-index: 40;
  }
  .msg {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .err {
    color: color-mix(in srgb, var(--tk-danger) 60%, var(--tk-bg));
    overflow-wrap: anywhere;
  }
  .undo {
    border-color: color-mix(in srgb, var(--tk-bg) 40%, transparent);
    color: var(--tk-bg);
    flex: none;
  }
  .undo:hover:not(:disabled) {
    background: color-mix(in srgb, var(--tk-bg) 14%, transparent);
    color: var(--tk-bg);
  }
  kbd {
    border: 1px solid currentColor;
    border-radius: 4px;
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
    opacity: 0.8;
    padding: 0 3px;
  }
  .bar {
    animation-fill-mode: forwards;
    animation-name: drain;
    animation-timing-function: linear;
    background: var(--tk-accent);
    bottom: 0;
    height: 2px;
    left: 0;
    position: absolute;
    transform-origin: left;
    width: 100%;
  }
  .bar.paused {
    animation: none;
  }
  @keyframes drain {
    to {
      transform: scaleX(0);
    }
  }
  /* Calm by default: a static bar, not one that empties at once. */
  @media (prefers-reduced-motion: reduce) {
    .bar {
      animation: none;
    }
  }
</style>
