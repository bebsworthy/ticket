<script lang="ts">
  // TCK-6cbv: the human's "Need more context" control on an OPEN question
  // (minimal — TCK-7v8m's full question page replaces it). Unflagged: a
  // button that opens an optional note and sends the request. Flagged: the
  // request's note and a Withdraw action (the "Waiting on agent" marker
  // rides the caller's row header). The caller owns the writes (Detail's
  // Q&A panel, the inbox rows).
  import type { QuestionView } from "../api/types.ts";

  let {
    clarify,
    disabled = false,
    onask,
    onwithdraw,
  }: {
    clarify: QuestionView["clarify"];
    disabled?: boolean;
    onask: (note: string) => Promise<boolean>;
    onwithdraw: () => void;
  } = $props();

  let composing = $state(false);
  let note = $state("");

  async function send(): Promise<void> {
    if (await onask(note)) {
      composing = false;
      note = "";
    }
  }
</script>

{#if clarify}
  <div class="clarify flagged" data-testid="question-clarify">
    <span class="note" data-testid="question-clarify-note">
      Need more context{clarify.note ? `: ${clarify.note}` : ""}
    </span>
    <button
      type="button"
      class="tk-btn tk-btn-ghost tk-btn-sm"
      data-testid="question-unclarify"
      {disabled}
      onclick={onwithdraw}>Withdraw</button
    >
  </div>
{:else if composing}
  <div class="clarify" data-testid="question-clarify-form">
    <textarea
      rows="2"
      placeholder="What is missing? (optional)"
      data-testid="question-clarify-text"
      bind:value={note}
    ></textarea>
    <button
      type="button"
      class="tk-btn tk-btn-secondary tk-btn-sm"
      data-testid="question-clarify-send"
      {disabled}
      onclick={() => void send()}>Ask the agent</button
    >
    <button
      type="button"
      class="tk-btn tk-btn-ghost tk-btn-sm"
      data-testid="question-clarify-cancel"
      onclick={() => (composing = false)}>Cancel</button
    >
  </div>
{:else}
  <div class="clarify">
    <button
      type="button"
      class="tk-btn tk-btn-ghost tk-btn-sm"
      data-testid="question-clarify-open"
      {disabled}
      onclick={() => (composing = true)}>Need more context</button
    >
  </div>
{/if}

<style>
  .clarify {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
    margin-top: var(--tk-space-2);
    font-size: var(--tk-font-size-sm);
  }
  .clarify textarea {
    flex: 1 1 16rem;
    font: inherit;
  }
  .note {
    color: var(--tk-text-muted);
  }
</style>
