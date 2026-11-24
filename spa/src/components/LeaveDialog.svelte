<script lang="ts">
  // LeaveDialog (TCK-hr1p) — the app's own "leave with unsaved edits?": the
  // router asks (`router.leave`, `router.ask`), Stay and Esc keep the page,
  // Leave does what was asked for. Not `window.confirm`: a browser that
  // answers that by itself left a click without any effect or message.
  import { AlertDialog } from "bits-ui";
  import { router } from "../lib/router.svelte.ts";

  let { question }: { question: string } = $props();

  let stay: HTMLButtonElement | undefined = $state();
</script>

<AlertDialog.Root open onOpenChange={(next) => { if (!next) router.answer(false); }}>
  <AlertDialog.Content
    class="leave-overlay"
    data-testid="leave-dialog"
    data-own-keys
    onOpenAutoFocus={(event) => {
      event.preventDefault();
      // A frame later: never under the Enter that brought the question.
      requestAnimationFrame(() => stay?.focus());
    }}
    onkeydown={(event: KeyboardEvent) => {
      // The page's keys are off, ⌘K and `?` too. Escape passes: the dialog
      // closes on it from the document.
      if (event.key !== "Escape") event.stopPropagation();
    }}
  >
    <div class="leave">
      <AlertDialog.Title class="leave-question" data-testid="leave-question">{question}</AlertDialog.Title>
      <footer>
        <button
          type="button"
          class="tk-btn tk-btn-secondary"
          data-testid="leave-stay"
          bind:this={stay}
          onclick={() => router.answer(false)}>Stay</button
        >
        <button
          type="button"
          class="tk-btn tk-btn-primary"
          data-testid="leave-leave"
          onclick={() => router.answer(true)}>Leave</button
        >
      </footer>
    </div>
  </AlertDialog.Content>
</AlertDialog.Root>

<style>
  /* Over the drawer, the phone's panel, the asset editor and its toasts. */
  :global(.leave-overlay) {
    align-items: center;
    background: color-mix(in srgb, var(--tk-bg) 70%, transparent);
    display: flex;
    inset: 0;
    justify-content: center;
    outline: none;
    padding: var(--tk-space-4);
    position: fixed;
    z-index: 460;
  }
  .leave {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    box-shadow: var(--tk-shadow-pop);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-4);
    max-width: 26rem;
    padding: var(--tk-space-4);
    width: 100%;
  }
  .leave :global(.leave-question) {
    font-size: var(--tk-font-size);
    line-height: 1.5;
    white-space: pre-line;
  }
  footer {
    display: flex;
    gap: var(--tk-space-2);
    justify-content: flex-end;
  }
</style>
