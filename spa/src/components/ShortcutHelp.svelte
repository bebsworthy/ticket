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

  // TCK-0098: h/l and the real new-ticket key `c` (the sheet used to
  // list "+ New" — a button — as if it were a key); the bulk toggle moved
  // to alt/⌥-click because ⌘/ctrl-click now opens a card in a new tab.
  const board = [
    ["j / k", "Move the card cursor down / up"],
    ["h / l", "Move the card cursor to the previous / next column"],
    ["c", "New ticket — in the cursor's column, with the active theme filter"],
    ["x", "Toggle the cursor card in the bulk selection"],
    ["shift j / k", "Extend the bulk selection while walking the cursor"],
    ["⌥/alt-click", "Toggle a card in the bulk selection; shift-click selects a range"],
    ["⌘/ctrl-click", "Open a card in a new tab (middle-click too)"],
    ["1 … 6", "Move the bulk selection — or the cursor ticket: idea backlog todo doing done canceled"],
    ["↵", "Open the selected ticket"],
    ["esc", "Clear the bulk selection, then the cursor"],
    ["/", "Jump to the Find field"],
  ];
  // TCK-0100: the Questions inbox's answering keys (lib/inboxKeys.ts).
  const questions = [
    ["j / k", "Move to the next / previous question"],
    ["1 … 9", "Pick that suggestion of the focused question (nothing is sent yet)"],
    ["↵", "Approve the picked suggestion — or, with no pick, open the ticket"],
    ["o", "Open the focused question's ticket"],
    ["esc", "Drop the pick, then the focus"],
  ];
  const global = [
    ["⌘K / ctrl K", "Command palette — jump or run"],
    ["?", "This sheet"],
    // TCK-0099: the detail page's edit key.
    ["e (detail)", "Edit the open description or spec"],
    ["⌘S (detail)", "Save the open editor pane"],
    ["esc (detail)", "Back to the board"],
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
          <h2>Keyboard shortcuts</h2>
          <section>
            <h3 class="tk-section-label">Board</h3>
            {#each board as [keys, description] (keys)}
              <p><kbd>{keys}</kbd><span>{description}</span></p>
            {/each}
          </section>
          <section>
            <h3 class="tk-section-label">Questions</h3>
            {#each questions as [keys, description] (keys)}
              <p><kbd>{keys}</kbd><span>{description}</span></p>
            {/each}
          </section>
          <section>
            <h3 class="tk-section-label">Everywhere</h3>
            {#each global as [keys, description] (keys)}
              <p><kbd>{keys}</kbd><span>{description}</span></p>
            {/each}
          </section>
          <button type="button" class="tk-btn tk-btn-secondary" onclick={() => (help.open = false)}>Close</button>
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
    /* TCK-0100: four sections now — scroll inside the sheet on short
       viewports instead of clipping. */
    max-height: 90vh;
    max-width: 30rem;
    overflow-y: auto;
    padding: var(--tk-space-4);
    width: min(92vw, 30rem);
  }
  /* TCK-0101: the sheet's title is a dialog title (lg, the themes modal
     scale); its sections wear .tk-section-label (tokens.css). */
  h2 {
    font-size: var(--tk-font-size-lg);
    font-weight: 600;
    margin: 0;
  }
  h3 {
    border-bottom: 1px solid var(--tk-border);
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
  }
</style>
