<script lang="ts">
  // ConflictCommands — the acceptance surface for sync conflicts
  // (TCK-0018/0020/0023): the byte-pinned resolve commands rendered as
  // copyable code lines, VERBATIM (never re-formatted, never truncated —
  // agents relay these strings into a terminal). Copy uses the clipboard
  // API when available; jsdom tests assert the rendered text.
  let { commands, reason = null }: { commands: string[]; reason?: string | null } = $props();

  let copied = $state<number | null>(null);

  async function copy(index: number, command: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(command);
      copied = index;
      setTimeout(() => {
        copied = null;
      }, 1500);
    } catch {
      copied = null;
    }
  }
</script>

<div class="conflict" data-testid="conflict-commands">
  {#if reason}
    <p class="reason">{reason}</p>
  {/if}
  <ul>
    {#each commands as command, index (command)}
      <li>
        <code data-testid="conflict-command">{command}</code>
        <button type="button" onclick={() => void copy(index, command)}>
          {copied === index ? "copied" : "copy"}
        </button>
      </li>
    {/each}
  </ul>
</div>

<style>
  .conflict {
    border: 1px solid var(--tk-danger);
    border-radius: var(--tk-radius);
    margin: var(--tk-space-3) 0;
    padding: var(--tk-space-3);
  }
  .reason {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 var(--tk-space-2);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
    justify-content: space-between;
  }
  code {
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    overflow-wrap: anywhere;
  }
  button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px 8px;
  }
</style>
