<script lang="ts">
  // InlineEdit (TCK-sf0w) — a one-line edit in place of the text it edits:
  // Enter saves, Esc cancels (and closes nothing around it), a failed save
  // shows its message and keeps the text.
  import type { Snippet } from "svelte";
  import { on } from "svelte/events";

  let {
    value,
    label,
    testid,
    suffix = "",
    mono = false,
    save,
    onCancel,
    children,
  }: {
    value: string;
    label: string;
    testid: string;
    /** Shown after the input, not edited (a file's extension). */
    suffix?: string;
    mono?: boolean;
    save: (text: string) => Promise<void>;
    onCancel: () => void;
    /** The hint under the input. */
    children: Snippet;
  } = $props();

  // svelte-ignore state_referenced_locally
  let draft = $state(value);
  let saving = $state(false);
  let error = $state<string | null>(null);

  async function submit(): Promise<void> {
    if (saving) return;
    saving = true;
    error = null;
    try {
      await save(draft);
    } catch (cause) {
      error = cause instanceof Error ? cause.message : String(cause);
    } finally {
      saving = false;
    }
  }

  // On the element itself, not delegated: an Esc here must not reach the
  // document, where a dialog around the input would close on it.
  function keys(input: HTMLInputElement): () => void {
    input.focus({ preventScroll: true });
    input.select();
    return on(input, "keydown", (event) => {
      event.stopPropagation();
      if (event.key === "Enter" && !event.isComposing) {
        event.preventDefault();
        void submit();
      } else if (event.key === "Escape") {
        event.preventDefault();
        onCancel();
      }
    });
  }
</script>

<div class="line">
  <input
    class="inline-input"
    class:mono
    type="text"
    aria-label={label}
    aria-invalid={error !== null}
    data-testid={testid}
    readonly={saving}
    bind:value={draft}
    {@attach keys}
  />{#if suffix !== ""}<span class="suffix">{suffix}</span>{/if}
</div>
<p class="edit-hint">{@render children()}</p>
{#if error !== null}
  <p class="edit-error" role="alert" data-testid={`${testid}-error`}>{error}</p>
{/if}

<style>
  .line {
    align-items: center;
    display: flex;
    gap: 2px;
  }
  .inline-input {
    background: var(--tk-surface);
    border: 1px solid var(--tk-accent);
    border-radius: 4px;
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--tk-accent) 18%, transparent);
    box-sizing: border-box;
    color: var(--tk-text);
    flex: 1;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    min-width: 0;
    outline: none;
    padding: 2px 6px;
    width: 100%;
  }
  @media (max-width: 767.98px), (pointer: coarse) {
    .inline-input {
      min-height: 40px;
    }
  }
  .inline-input.mono,
  .suffix {
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
  }
  .suffix {
    color: var(--tk-text-muted);
    flex: none;
  }
  .edit-hint {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 3px 0 0;
  }
  .edit-error {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-xs);
    margin: 2px 0 0;
    overflow-wrap: anywhere;
  }
</style>
