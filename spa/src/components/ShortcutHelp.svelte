<script lang="ts">
  // ShortcutHelp (G2, TCK-0034) — the `?` sheet: every binding on one
  // card. Doubles as documentation for newcomers; the palette footer
  // links here too.
  //
  // TCK-0069: the sheet is a Bits UI Dialog now — focus trap + restore,
  // Escape and outside-press dismissal come from the primitive (the
  // hand-rolled svelte:window Esc handler is gone). `help.open` stays the
  // single source of truth: the shell hotkey and the palette footer set
  // it, the Dialog reports closes back through onOpenChange, and the
  // detail-Esc ladder's `palette.open || help.open` guard keeps reading it
  // (TCK-0048). Content renders inline (no portal) so test-scoped DOM
  // queries keep seeing the testids.
  import { Dialog } from "bits-ui";
  import { help } from "../lib/help.svelte.ts";

  const board = [
    ["j / k", "move the card cursor down / up"],
    ["x", "toggle the cursor card in the bulk selection"],
    ["shift j / k", "extend the bulk selection while walking the cursor"],
    ["⌘/ctrl-click", "toggle a card in the bulk selection; shift-click selects a range"],
    ["1 … 6", "move the bulk selection — or the cursor ticket: idea backlog todo doing done canceled"],
    ["↵", "open the selected ticket"],
    ["esc", "clear the bulk selection, then the cursor"],
    ["/", "jump to the find field"],
    ["+ New", "create a ticket from anywhere"],
  ];
  const global = [
    ["⌘K / ctrl K", "command palette — jump or run"],
    ["?", "this sheet"],
    ["⌘S (detail)", "save the open editor pane"],
    ["esc (detail)", "back to the board"],
  ];
</script>

{#if help.open}
  <!-- display:contents wrapper: gives the scoped styles a local anchor for
       the class rendered by bits (bits renders the class prop verbatim —
       no Svelte scope hash — so `.overlay` is reached via :global). -->
  <div class="anchored">
    <Dialog.Root open onOpenChange={(next) => (help.open = next)}>
      <!-- The Content IS the overlay (fixed, full-viewport): a background
           click lands on Content itself, so the old target === currentTarget
           check still dismisses. -->
      <Dialog.Content
        class="overlay"
        data-testid="help-overlay"
        aria-label="keyboard shortcuts"
        onclick={(event) => {
          if (event.target === event.currentTarget) help.open = false;
        }}
      >
        <div class="sheet" data-testid="shortcut-help">
          <h2>keyboard</h2>
          <section>
            <h3>board</h3>
            {#each board as [keys, description] (keys)}
              <p><kbd>{keys}</kbd><span>{description}</span></p>
            {/each}
          </section>
          <section>
            <h3>everywhere</h3>
            {#each global as [keys, description] (keys)}
              <p><kbd>{keys}</kbd><span>{description}</span></p>
            {/each}
          </section>
          <button type="button" onclick={() => (help.open = false)}>close</button>
        </div>
      </Dialog.Content>
    </Dialog.Root>
  </div>
{/if}

<style>
  .anchored {
    display: contents;
  }
  .anchored :global(.overlay) {
    align-items: center;
    background: color-mix(in srgb, var(--tk-text) 25%, transparent);
    display: flex;
    inset: 0;
    justify-content: center;
    position: fixed;
    z-index: 400;
  }
  .sheet {
    background: var(--tk-surface-raised, var(--tk-surface));
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    box-shadow: var(--tk-shadow-pop, 0 12px 32px rgb(0 0 0 / 18%));
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
    max-width: 30rem;
    padding: var(--tk-space-4);
    width: min(92vw, 30rem);
  }
  h2,
  h3 {
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  h2 {
    text-transform: lowercase;
  }
  h3 {
    border-bottom: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    padding-bottom: var(--tk-space-1);
  }
  p {
    align-items: baseline;
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
    margin: var(--tk-space-1) 0;
  }
  kbd {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    flex: none;
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs, 11px);
    min-width: 6.5rem;
    padding: 0 var(--tk-space-2);
    text-align: center;
  }
  button {
    align-self: flex-end;
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px var(--tk-space-3);
  }
  button:hover {
    border-color: var(--tk-accent);
  }
</style>
