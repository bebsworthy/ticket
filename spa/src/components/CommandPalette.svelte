<script lang="ts">
  // CommandPalette (G2, TCK-0034; actions TCK-0055) — the fast path: ⌘K
  // anywhere, type a fragment of a title (or a ticket ID), Enter, and you
  // are there — or run a COMMAND: navigation, project switch, dark mode,
  // and (on the board) filter/sort/clear through the board command
  // channel (lib/boardCommands.svelte.ts). The registry lives in
  // lib/paletteCommands.svelte.ts; this component owns the interaction:
  // one input, one list, substring filtering, arrow keys, Enter — no
  // chrome beyond itself.
  //
  // Jump results come from GET /api/search scoped to TITLES across ALL
  // statuses (unlike /api/tasks' open-scope list), so done/canceled
  // tickets are reachable too. A title miss at the server's 3-char
  // threshold falls back to a full-text pass (`scope=all`) — body/spec
  // hits jump as well, labelled "body match" (TCK-0055, audit J9).
  //
  // TCK-0094: FTS never indexes ids, so an id-shaped query (`KITE-0003`,
  // `kite-3`, `0003`, `3` — lib/paletteJump.ts) is looked up exactly via
  // GET /api/tasks/{id} beside the search, below the 2-char search
  // threshold too. A hit becomes the FIRST row (ahead of commands, so
  // Enter jumps), carrying its title and status; closed tickets resolve
  // like any other, tombstones and 404s yield no row.
  import { untrack } from "svelte";
  import { projectsList, search, themesList } from "../api/registry.ts";
  import { taskShow } from "../api/tasks.ts";
  import type { ProjectRow, SearchRow, ThemeRow } from "../api/types.ts";
  import { SERVER_Q_MIN } from "../lib/boardFilters.ts";
  import { help } from "../lib/help.svelte.ts";
  import { buildPaletteCommands } from "../lib/paletteCommands.svelte.ts";
  import { router } from "../lib/router.svelte.ts";
  import { closePalette, palette } from "../lib/palette.svelte.ts";
  import { jumpIdFor } from "../lib/paletteJump.ts";
  import SnippetText from "./SnippetText.svelte";
  import StatusBadge from "./StatusBadge.svelte";
  import { projectKey, useQuery } from "../state/queries.svelte.ts";

  /** The route's project; null on the cross-project inbox (TCK-st5d), where
   * there are commands but no tickets to search. */
  let { code }: { code: string | null } = $props();

  // Captured once (the shell keys the palette by project).
  const projectCode = untrack(() => code);

  let query = $state("");
  let rows = $state<SearchRow[]>([]);
  // TCK-0094: the exact-id row (null = the query isn't an id, or no such
  // live ticket in this project).
  let idHit = $state<{ id: string; title: string; status: string } | null>(null);
  let active = $state(0);
  let busy = $state(false);
  let inputEl: HTMLInputElement | undefined = $state();

  // The registry's dynamic rows read the SAME cache entries the switcher
  // (projects) and the board/themes view (themes) mount — shared keys,
  // so opening the palette costs no extra fetches where those live.
  const projects = useQuery<ProjectRow[]>("/api/projects", projectsList);
  const themes =
    projectCode === null ? null : useQuery<ThemeRow[]>(projectKey(projectCode, "/api/themes"), themesList);

  $effect(() => {
    projects.mounted = true;
    if (themes) themes.mounted = true;
    return () => {
      projects.mounted = false;
      if (themes) themes.mounted = false;
    };
  });

  $effect(() => {
    if (palette.open) queueMicrotask(() => inputEl?.focus());
    else {
      query = "";
      rows = [];
      idHit = null;
      flight += 1; // an in-flight search must not repopulate a closed palette
      if (searchTimer) clearTimeout(searchTimer); // …nor a debounce that fires after close
      searchTimer = null;
      inflight = null;
      settledQuery = "";
      busy = false;
      active = 0;
      bodyFallback = false;
    }
  });

  let commands = $derived(
    buildPaletteCommands(projectCode, {
      projects: projects.data,
      themes: themes?.data,
    }),
  );

  // A command filter narrows the registry with plain substring matching;
  // jump rows (below) keep their own debounced search.
  let filteredCommands = $derived(
    commands.filter((command) =>
      command.label.toLowerCase().includes(query.trim().toLowerCase()),
    ),
  );

  // Whether the listed rows came from the full-text fallback (all of
  // them did — the flag rides the search that produced them).
  let bodyFallback = $state(false);

  // The freshness token: only the latest query's answers land (the id
  // lookup and the search race each other and the next keystroke).
  let flight = 0;
  // TCK-0094 follow-up: the trimmed query the listed id/search rows answer
  // (set only when a flight LANDS), and the latest flight's promise — Enter
  // on a query the rows don't answer yet waits on it (submit, below).
  let settledQuery = "";
  let inflight: Promise<void> | null = null;

  /** TCK-0094: the exact-id probe — a miss (404, tombstone, any error) is
   * simply no row; the palette never shows an error surface. */
  async function lookupId(id: string): Promise<typeof idHit> {
    try {
      const data = await taskShow(id);
      if (data.deleted) return null;
      return { id: data.ticket.id, title: data.ticket.title, status: data.ticket.status };
    } catch {
      return null;
    }
  }

  async function runSearch(text: string): Promise<void> {
    const mine = ++flight;
    const trimmed = text.trim();
    const jumpId = projectCode === null ? null : jumpIdFor(trimmed, projectCode);
    const idLookup = jumpId ? lookupId(jumpId) : Promise.resolve(null);
    let found: SearchRow[] = [];
    let fallback = false;
    const searches = projectCode !== null && trimmed.length >= 2;
    busy = jumpId !== null || searches;
    if (searches) {
      try {
        found = await search(trimmed, "title", 8);
        if (found.length === 0 && trimmed.length >= SERVER_Q_MIN) {
          found = await search(trimmed, "all", 8);
          fallback = true;
        }
      } catch {
        found = []; // palette jumps degrade silently — never an error surface
        fallback = false;
      }
    }
    const hit = await idLookup;
    if (mine !== flight) return; // a newer query (or a close) owns the list
    settledQuery = trimmed;
    idHit = hit;
    // The id row already names that ticket — no duplicate search row.
    rows = hit ? found.filter((row) => row.id !== hit.id) : found;
    bodyFallback = fallback && rows.length > 0;
    busy = false;
  }

  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  function onInput(value: string): void {
    query = value;
    active = 0;
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      searchTimer = null;
      inflight = runSearch(value);
    }, 160);
  }

  // Row layout: [id hit?] [commands…] [search rows…].
  let idCount = $derived(idHit ? 1 : 0);
  let rowOffset = $derived(idCount + filteredCommands.length);
  let total = $derived(rowOffset + rows.length);

  function move(delta: 1 | -1): void {
    if (total === 0) return;
    active = (active + delta + total) % total;
  }

  function jump(id: string): void {
    router.go(`/${id.split("-")[0]!}/t/${encodeURIComponent(id)}`);
  }

  /**
   * Enter acts on the CURRENT query (TCK-0094 follow-up). The rows may
   * still answer the previous one — "number 1" listed KITE-0001, then
   * "7⏎" inside the debounce jumped to KITE-0001. When they are stale:
   * a command highlighted under a query that can't produce an id row runs
   * at once (commands filter synchronously and precede search rows);
   * otherwise the pending debounce is flushed, its flight awaited, and the
   * FIRST row of the fresh layout runs — nothing when there is none, or
   * when the query changed / the palette closed meanwhile.
   */
  async function submit(): Promise<void> {
    const current = query.trim();
    if (current === settledQuery) {
      execute(active);
      return;
    }
    if ((projectCode === null || jumpIdFor(current, projectCode) === null) && active >= idCount && active < rowOffset) {
      execute(active);
      return;
    }
    if (searchTimer) {
      clearTimeout(searchTimer);
      searchTimer = null;
      inflight = runSearch(query);
    }
    await inflight;
    if (!palette.open || query.trim() !== current || settledQuery !== current) return;
    execute(0);
  }

  function execute(index: number): void {
    if (index < idCount) {
      if (!idHit) return;
      jump(idHit.id);
    } else if (index < rowOffset) {
      filteredCommands[index - idCount]?.run();
    } else {
      const row = rows[index - rowOffset];
      if (!row) return;
      jump(row.id);
    }
    closePalette();
  }

  // TCK-0095: the raw `«…»`-marked snippet — SnippetText renders the hits.
  function snippet(row: SearchRow): string {
    const titleHit = row.hits.find((hit) => hit.source === "title");
    return (titleHit ?? row.hits[0])?.snippet ?? "";
  }

  // AT wiring: the input is a combobox whose options live in the listbox
  // below; aria-activedescendant names the highlighted row's id.
  const LIST_ID = "palette-listbox";
  let activeDescendant = $derived.by(() => {
    if (total === 0) return undefined;
    if (active < idCount) return "palette-id-hit";
    return active < rowOffset
      ? `palette-command-${active - idCount}`
      : `palette-result-${active - rowOffset}`;
  });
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
        role="combobox"
        aria-expanded="true"
        aria-controls={LIST_ID}
        aria-activedescendant={activeDescendant}
        aria-label="command palette"
        placeholder={projectCode === null ? "Type a command…" : "Jump to a ticket, or type a command…"}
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
            void submit();
          } else if (event.key === "Escape") {
            event.preventDefault();
            closePalette();
          }
        }}
      />
      <ul role="listbox" id={LIST_ID} data-testid="palette-list">
        {#if idHit}
          <li role="option" id="palette-id-hit" class:active={active === 0} aria-selected={active === 0}>
            <button
              type="button"
              data-testid="palette-result"
              data-id={idHit.id}
              data-match="id"
              onpointerenter={() => (active = 0)}
              onclick={() => execute(0)}
            >
              <span class="mono">{idHit.id}</span>
              <span class="snippet">{idHit.title}</span>
              <StatusBadge status={idHit.status} />
            </button>
          </li>
        {/if}
        {#each filteredCommands as command, index (command.id)}
          <li
            role="option"
            id={`palette-command-${index}`}
            class:active={active === idCount + index}
            aria-selected={active === idCount + index}
          >
            <button
              type="button"
              data-testid="palette-command"
              onpointerenter={() => (active = idCount + index)}
              onclick={() => execute(idCount + index)}
            >
              <span class="label">{command.label}</span>
              {#if command.hint}<span class="hint">{command.hint}</span>{/if}
            </button>
          </li>
        {/each}
        {#each rows as row, index (row.id)}
          <li
            role="option"
            id={`palette-result-${index}`}
            class:active={active === rowOffset + index}
            aria-selected={active === rowOffset + index}
          >
            <button
              type="button"
              data-testid="palette-result"
              data-id={row.id}
              onpointerenter={() => (active = rowOffset + index)}
              onclick={() => execute(rowOffset + index)}
            >
              <span class="mono">{row.id}</span>
              <span class="snippet"><SnippetText text={snippet(row)} /></span>
              {#if bodyFallback}<span class="hint">body match</span>{/if}
            </button>
          </li>
        {/each}
        {#if total === 0 && !busy}
          <li class="none" data-testid="palette-empty">
            {projectCode === null
              ? "No command matches"
              : query.trim().length >= 2
                ? "No tickets match"
                : "Type to jump — ⌘K closes"}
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
          All shortcuts ?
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
    /* TCK-0078 (F13): the overlay is the fixed layer — it carries the
       safe-area insets (max() keeps the 12vh drop on inset-free screens). */
    padding: max(12vh, env(safe-area-inset-top, 0px))
      max(var(--tk-space-4), env(safe-area-inset-right, 0px)) var(--tk-space-4)
      max(var(--tk-space-4), env(safe-area-inset-left, 0px));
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
    /* dvh (TCK-0078 F6): the virtual keyboard shrinks the honest
       viewport — the list follows instead of overflowing under it. */
    max-height: 46vh;
    max-height: 46dvh;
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
