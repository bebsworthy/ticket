<script lang="ts">
  // RelationsPanel (TCK-0025) — the three link lists (blocks / blocked-by
  // / related) with title chips, an "+ add" picker (search by id or title
  // over GET /api/tasks + q=, kind select), and remove (DELETE link).
  // Built as a SHARED component: TCK-0028 embeds this same panel in its
  // manager view — the contract is exactly {id, links, onChanged}.
  //
  // Wire reality (TCK-0020): link lists are not a wire resource — they
  // ride `task show` as PLAIN ID ARRAYS, and the {id,title} rows exist
  // only in the CLI `links` view. The panel therefore takes the show
  // payload's id arrays verbatim and resolves TITLES itself (one taskShow
  // per unknown id, cached for the panel's life — the id is the anchor,
  // the title is decoration).
  //
  // The API's cycle warning (data.cycle on a `blocks` add that closed a
  // cycle) renders inline VERBATIM — `⚠ blocks cycle detected: A → B → A`,
  // the TCK-0007 bytes, never re-formatted. Errors (self-link, duplicate,
  // missing ticket) render inline as the server worded them.
  import { linkAdd, linkRemove, type LinkKindName, type LinkChangeData } from "../api/links.ts";
  import { taskShow, tasksList } from "../api/tasks.ts";
  import type { LinkIds, Ticket } from "../api/types.ts";

  let {
    id,
    links,
    onChanged = undefined,
  }: {
    id: string;
    /** The show payload's link id arrays, verbatim (LinkIds). */
    links: LinkIds;
    /** Host refresh hook — called after every successful mutation. */
    onChanged?: () => void;
  } = $props();

  const LISTS: Array<{ key: keyof LinkIds; label: string; kind: LinkKindName }> = [
    { key: "blocks", label: "blocks", kind: "blocks" },
    { key: "blocked_by", label: "blocked-by", kind: "blocked-by" },
    { key: "related", label: "related", kind: "related" },
  ];

  // --- titles (id -> title, resolved lazily, kept for the panel's life) ---------------

  let titles = $state<Record<string, string>>({});
  const resolving = new Set<string>();

  $effect(() => {
    const ids = [...links.blocks, ...links.blocked_by, ...links.related];
    const missing = ids.filter((row) => titles[row] === undefined && !resolving.has(row));
    if (missing.length === 0) return;
    for (const row of missing) resolving.add(row);
    void (async () => {
      for (const row of missing) {
        try {
          const data = await taskShow(row);
          titles = { ...titles, [row]: data.ticket.title };
        } catch {
          titles = { ...titles, [row]: "" }; // unknown titles never wedge the chip
        } finally {
          resolving.delete(row);
        }
      }
    })();
  });

  // --- mutations -----------------------------------------------------------------------

  let busy = $state(false);
  let notice = $state<string | null>(null); // the verbatim cycle warning
  let error = $state<string | null>(null);

  function renderCycle(change: LinkChangeData): void {
    notice = change.cycle
      ? `⚠ blocks cycle detected: ${change.cycle.join(" → ")}`
      : null;
  }

  async function addLink(kind: LinkKindName, other: string): Promise<void> {
    if (busy) return;
    busy = true;
    error = null;
    notice = null;
    try {
      renderCycle(await linkAdd(id, kind, other));
      pickerOpen = false;
      onChanged?.();
    } catch (cause) {
      error = (cause as Error).message;
    } finally {
      busy = false;
    }
  }

  async function removeLink(kind: LinkKindName, other: string): Promise<void> {
    if (busy) return;
    busy = true;
    error = null;
    notice = null;
    try {
      await linkRemove(id, kind, other);
      onChanged?.();
    } catch (cause) {
      error = (cause as Error).message;
    } finally {
      busy = false;
    }
  }

  // --- the "+ add" picker ----------------------------------------------------------------

  let pickerOpen = $state(false);
  let pickerKind = $state<LinkKindName>("blocks");
  let query = $state("");
  let results = $state<Ticket[]>([]);
  let searching = $state(false);
  let searchTimer: ReturnType<typeof setTimeout> | null = null;

  function openPicker(): void {
    pickerOpen = true;
    error = null;
    notice = null;
    void search("");
  }

  function closePicker(): void {
    pickerOpen = false;
    query = "";
    results = [];
  }

  function onQueryInput(text: string): void {
    query = text;
    if (searchTimer !== null) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void search(text), 200);
  }

  /** True when the entry is already linked in ANY list (or is the ticket itself). */
  function unavailable(entry: Ticket): boolean {
    return (
      entry.id === id ||
      links.blocks.includes(entry.id) ||
      links.blocked_by.includes(entry.id) ||
      links.related.includes(entry.id)
    );
  }

  /**
   * Search candidates: both status groups carry `q` (the GET default is
   * open-only; `q` filters titles server-side over the WHOLE project
   * before its 50-row window). The client filter adds the id dimension —
   * `q` is title-only server-side — and an exact-id `task show` probe
   * catches ids whose titles do not mention the needle.
   */
  async function search(text: string): Promise<void> {
    const raw = text.trim();
    const needle = raw.toLowerCase();
    searching = true;
    try {
      const fetches: Promise<Ticket[]>[] = [
        tasksList({ status: ["open"], q: raw || undefined }).then((data) => data.rows),
        tasksList({ status: ["closed"], q: raw || undefined }).then((data) => data.rows),
      ];
      if (/^[A-Za-z][A-Za-z0-9]*-\d+$/.test(raw)) {
        // An id-shaped needle: look the exact id up (404 just adds nothing).
        fetches.push(
          taskShow(raw)
            .then((data) => [data.ticket])
            .catch(() => []),
        );
      }
      const merged: Ticket[] = [];
      const seen = new Set<string>();
      for (const rows of await Promise.all(fetches)) {
        for (const row of rows) {
          if (seen.has(row.id)) continue;
          seen.add(row.id);
          merged.push(row);
        }
      }
      results = merged
        .filter(
          (row) =>
            !needle ||
            row.id.toLowerCase().includes(needle) ||
            row.title.toLowerCase().includes(needle),
        )
        .slice(0, 10);
    } catch {
      results = [];
    } finally {
      searching = false;
    }
  }
</script>

<div class="relations" data-testid="relations-panel">
  <h3>
    links
    <button type="button" data-testid="relations-add" onclick={pickerOpen ? closePicker : openPicker}>
      + add
    </button>
  </h3>

  {#if notice}
    <p class="cycle" data-testid="cycle-warning">{notice}</p>
  {/if}
  {#if error}
    <p class="error" data-testid="links-error">{error}</p>
  {/if}

  {#each LISTS as list (list.key)}
    <section class="group" data-testid="relations-{list.key}">
      <h4>
        {list.label}
        {#if links[list.key].length > 0}<span class="count">{links[list.key].length}</span>{/if}
      </h4>
      {#if links[list.key].length === 0}
        <p class="none">none</p>
      {:else}
        <ul>
          {#each links[list.key] as entry (entry)}
            <li>
              <span
                class="chip"
                data-testid="relations-chip"
                data-id={entry}
                title={titles[entry] ?? entry}
              >
                {entry}{titles[entry] ? ` · ${titles[entry]}` : ""}
              </span>
              <button
                type="button"
                data-testid="relations-remove"
                data-id={entry}
                disabled={busy}
                title="remove this link"
                onclick={() => void removeLink(list.kind, entry)}
              >
                ×
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/each}

  {#if pickerOpen}
    <div class="picker" data-testid="relations-picker">
      <label>
        kind
        <select data-testid="relations-picker-kind" bind:value={pickerKind}>
          <option value="blocks">blocks</option>
          <option value="blocked-by">blocked-by</option>
          <option value="related">related</option>
        </select>
      </label>
      <label>
        find
        <input
          data-testid="relations-picker-search"
          type="search"
          placeholder="id or title"
          value={query}
          oninput={(event) => onQueryInput(event.currentTarget.value)}
        />
      </label>
      <ul class="results">
        {#if searching && results.length === 0}
          <li class="none">searching…</li>
        {:else if results.length === 0}
          <li class="none">no candidates</li>
        {/if}
        {#each results as row (row.id)}
          <li>
            <button
              type="button"
              data-testid="relations-picker-result"
              data-id={row.id}
              disabled={busy || unavailable(row)}
              title={unavailable(row) ? "already linked (or this ticket)" : row.title}
              onclick={() => void addLink(pickerKind, row.id)}
            >
              {row.id} · {row.title}{row.status === "done" || row.status === "canceled" ? " (closed)" : ""}
            </button>
          </li>
        {/each}
      </ul>
    </div>
  {/if}
</div>

<style>
  .relations {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
  }
  h3 {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    justify-content: space-between;
    margin: 0;
    text-transform: lowercase;
  }
  h3 button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px var(--tk-space-2);
  }
  h3 button:hover {
    color: var(--tk-text);
  }
  h4 {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    text-transform: lowercase;
  }
  .count {
    color: var(--tk-text-muted);
    margin-left: var(--tk-space-1);
  }
  .group ul {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .group li {
    align-items: center;
    display: flex;
    gap: var(--tk-space-1);
    justify-content: space-between;
  }
  .chip {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font-size: var(--tk-font-size-sm);
    overflow: hidden;
    padding: 2px var(--tk-space-2);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .group button {
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    padding: 0 var(--tk-space-1);
  }
  .group button:hover {
    color: var(--tk-danger);
  }
  .none {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .cycle {
    color: var(--tk-danger);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .error {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .picker {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    padding: var(--tk-space-2);
  }
  .picker label {
    color: var(--tk-text-muted);
    display: flex;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
  }
  .picker select,
  .picker input {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  .results {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
    list-style: none;
    margin: 0;
    max-height: 12rem;
    overflow-y: auto;
    padding: 0;
  }
  .results button {
    background: none;
    border: none;
    border-radius: var(--tk-radius);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px var(--tk-space-1);
    text-align: left;
  }
  .results button:hover:enabled {
    background: var(--tk-surface);
  }
  .results button:disabled {
    color: var(--tk-text-muted);
    cursor: default;
    opacity: 0.6;
  }
</style>
