<script lang="ts">
  // ToastReason (TCK-s19b) — a warning toast's "Add reason": a button that
  // becomes a one-line form. `onopen` keeps the toast up while it is open.
  import { addReason, MAX_REASON, type ReasonTarget } from "../lib/reason.ts";

  let {
    target,
    onopen,
    onclose,
    onsaved,
  }: {
    target: ReasonTarget;
    onopen: () => void;
    onclose: () => void;
    onsaved: (text: string) => void;
  } = $props();

  let open = $state(false);
  let text = $state("");
  let saving = $state(false);
  let error = $state("");

  async function save(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    const reason = text.trim();
    if (reason === "" || saving) return;
    saving = true;
    error = "";
    try {
      await addReason(target, reason);
      onsaved(`reason added to ${target.id}`);
    } catch (failure) {
      error = (failure as Error).message;
    } finally {
      saving = false;
    }
  }
</script>

{#if open}
  <form class="reason" data-testid="toast-reason-form" onsubmit={save}>
    <!-- svelte-ignore a11y_autofocus -- the press on Add reason asked for it -->
    <input
      autofocus
      bind:value={text}
      maxlength={MAX_REASON}
      placeholder="Why?"
      aria-label="Reason for {target.id} in {target.status}"
      data-testid="toast-reason-input"
      onkeydown={(event) => {
        if (event.key !== "Escape") return;
        event.stopPropagation();
        onclose();
      }}
    />
    <button type="submit" disabled={saving || text.trim() === ""}>Save reason</button>
    {#if error}<span class="error" role="alert">{error}</span>{/if}
  </form>
{:else}
  <button
    type="button"
    class="add"
    data-testid="toast-reason"
    onclick={() => {
      open = true;
      onopen();
    }}>Add reason</button>
{/if}

<style>
  /* On the toast's inverted ground: colors come from the toast. */
  .reason {
    display: flex;
    flex: 1 1 100%;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
  }
  input,
  button {
    background: none;
    border: 1px solid currentcolor;
    border-radius: var(--tk-radius);
    color: inherit;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0 var(--tk-space-2);
  }
  input {
    flex: 1 1 10rem;
    min-width: 0;
  }
  input::placeholder {
    color: inherit;
    opacity: 0.7;
  }
  button {
    cursor: pointer;
    white-space: nowrap;
  }
  button:disabled {
    cursor: default;
    opacity: 0.6;
  }
  .error {
    flex: 1 1 100%;
  }
</style>
