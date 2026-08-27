<script lang="ts">
  // CommandPalette (G2, TCK-0034) — the fast path: ⌘K anywhere, type a
  // fragment of a title (or a ticket ID), Enter, and you are there.
  // Jump results come from GET /api/search scoped to TITLES across ALL
  // statuses (unlike /api/tasks' open-scope list), so done/canceled
  // tickets are reachable too. Static commands cover the three views and
  // ticket creation. The palette is deliberately minimal: one input, one
  // list, arrow keys, Enter — no chrome beyond itself.
  import { untrack } from "svelte";
  import { search } from "../api/registry.ts";
  import type { SearchRow } from "../api/types.ts";
  import { router } from "../lib/router.svelte.ts";
  import { closePalette, palette } from "../lib/palette.svelte.ts";
  import { requestNewTicket } from "../lib/newTicket.svelte.ts";
  import { help } from "../lib/help.svelte.ts";

  let { code }: { code: string } = $props();

  // Captured once (the shell keeps one instance per mount; the palette
  // never lives across project switches in the same instance).
  const projectCode = untrack(() => code);

  let query = $state("");
  let rows = $state<SearchRow[]>([]);
  let active = $state(0);
  let busy = $state(false);
  let inputEl: HTMLInputElement | undefined = $state();

  $effect(() => {
    if (palette.open) queueMicrotask(() => inputEl?.focus());
    else {
      query = "";
      rows = [];
      active = 0;
    }
  });

  let commands = $derived([
    {
      id: "cmd-board",
      label: "Go to board",
      run: () => router.go(`/${projectCode}`),
    },
    {
      id: "cmd-themes",
      label: "Go to themes",
      run: () => router.go(`/${projectCode}/themes`),
    },
    {
      id: "cmd-questions",
      label: "Go to questions",
      run: () => router.go(`/${projectCode}/q`),
    },
    {
      id: "cmd-new",
      label: "New ticket",
      hint: "opens on the board",
      run: () => {
        if (router.route.name !== "board") router.go(`/${projectCode}`);
        requestNewTicket();
      },
    },
    {
      id: "cmd-help",
      label: "Keyboard shortcuts",
      hint: "?",
      run: () => {
        help.open = true;
      },
    },
  ]);

  // Title search, debounced; every result navigates by ID. A command
  // filter narrows the static list with plain substring matching so both
  // halves behave identically while typing.
  let filteredCommands = $derived(
    commands.filter((command) =>
      command.label.toLowerCase().includes(query.trim().toLowerCase()),
    ),
  );

  async function runSearch(text: string): Promise<void> {
    const trimmed = text.trim();
    if (trimmed.length < 2) {
      rows = [];
      return;
    }
    busy = true;
    try {
      rows = await search(trimmed, "title", 8);
    } catch {
      rows = []; // palette jumps degrade silently — never an error surface
    } finally {
      busy = false;
    }
  }

  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  function onInput(value: string): void {
    query = value;
    active = 0;
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void runSearch(value), 160);
  }

  let total = $derived(filteredCommands.length + rows.length);

  function move(delta: 1 | -1): void {
    if (total === 0) return;
    active = (active + delta + total) % total;
  }

  function execute(index: number): void {
    if (index < filteredCommands.length) {
      filteredCommands[index]?.run();
    } else {
      const row = rows[index - filteredCommands.length];
      if (!row) return;
      const id = row.id;
      router.go(`/${id.split("-")[0]!}/t/${encodeURIComponent(id)}`);
    }
    closePalette();
  }

  function snippet(row: SearchRow): string {
    const titleHit = row.hits.find((hit) => hit.source === "title");
    return (titleHit ?? row.hits[0])?.snippet ?? "";
  }
</script>

{#if palette.open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="overlay"
    data-testid="palette-overlay"
    role="presentation"
    onclick={(event) => {
      if (event.target === event.currentTarget) closePalette();
    }}
  >
    <div class="palette" role="dialog" aria-label="command palette" data-testid="command-palette">
      <input
        bind:this={inputEl}
        data-testid="palette-input"
        type="text"
        placeholder="jump to a ticket, or type a command…"
        value={query}
        oninput={(event) => onInput(event.currentTarget.value)}
        onkeydown={(event) => {
          if (event.key === "ArrowDown") {
            event.preventDefault();
            move(1);
          } else if (event.key === "ArrowUp") {
            event.preventDefault();
            move(-1);
          } else if (event.key === "Enter") {
            event.preventDefault();
            execute(active);
          } else if (event.key === "Escape") {
            event.preventDefault();
            closePalette();
          }
        }}
      />
      <ul role="listbox" data-testid="palette-list">
        {#each filteredCommands as command, index (command.id)}
          <li role="option" class:active={active === index} aria-selected={active === index}>
            <button
              type="button"
              data-testid="palette-command"
              onpointerenter={() => (active = index)}
              onclick={() => execute(index)}
            >
              <span class="label">{command.label}</span>
              {#if command.hint}<span class="hint">{command.hint}</span>{/if}
            </button>
          </li>
        {/each}
        {#each rows as row, index (row.id)}
          <li
            role="option"
            class:active={active === filteredCommands.length + index}
            aria-selected={active === filteredCommands.length + index}
          >
            <button
              type="button"
              data-testid="palette-result"
              data-id={row.id}
              onpointerenter={() => (active = filteredCommands.length + index)}
              onclick={() => execute(filteredCommands.length + index)}
            >
              <span class="mono">{row.id}</span>
              <span class="snippet">{snippet(row)}</span>
            </button>
          </li>
        {/each}
        {#if total === 0 && !busy}
          <li class="none" data-testid="palette-empty">
            {query.trim().length >= 2 ? "no tickets match" : "type to jump — ⌘K closes"}
          </li>
        {/if}
      </ul>
      <footer>
        <span>↑↓ choose · ↵ open · esc close</span>
        <button
          type="button"
          class="linkish"
          onclick={() => {
            closePalette();
            help.open = true;
          }}
        >
          all shortcuts ?
        </button>
      </footer>
    </div>
  </div>
{/if}

<style>
  .overlay {
    align-items: flex-start;
    background: color-mix(in srgb, var(--tk-text) 25%, transparent);
    display: flex;
    inset: 0;
    justify-content: center;
    padding-top: 12vh;
    position: fixed;
    z-index: 400;
  }
  .palette {
    background: var(--tk-surface-raised, var(--tk-surface));
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    box-shadow: var(--tk-shadow-pop, 0 12px 32px rgb(0 0 0 / 18%));
    display: flex;
    flex-direction: column;
    max-width: 34rem;
    width: min(92vw, 34rem);
  }
  input {
    background: none;
    border: none;
    border-bottom: 1px solid var(--tk-border);
    font: inherit;
    font-size: var(--tk-font-size);
    outline: none;
    padding: var(--tk-space-3) var(--tk-space-4);
  }
  ul {
    display: flex;
    flex-direction: column;
    list-style: none;
    margin: 0;
    max-height: 46vh;
    overflow-y: auto;
    padding: var(--tk-space-1);
  }
  li button {
    align-items: baseline;
    background: none;
    border: none;
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    cursor: pointer;
    display: flex;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    padding: var(--tk-space-2) var(--tk-space-2);
    text-align: left;
    width: 100%;
  }
  li.active button,
  li button:hover {
    background: color-mix(in srgb, var(--tk-accent) 10%, transparent);
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .snippet {
    color: var(--tk-text-muted);
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .hint,
  footer {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs, 11px);
  }
  li.none {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-3);
  }
  footer {
    border-top: 1px solid var(--tk-border);
    display: flex;
    gap: var(--tk-space-3);
    justify-content: space-between;
    padding: var(--tk-space-2) var(--tk-space-4);
  }
  .linkish {
    background: none;
    border: none;
    color: var(--tk-accent);
    cursor: pointer;
    font: inherit;
    font-size: inherit;
    padding: 0;
  }
</style>
