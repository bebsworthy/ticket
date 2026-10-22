<script lang="ts">
  // RelationsPanel (TCK-0025, upgraded by TCK-0028) — the three link lists
  // (blocks / blocked-by / related) with title chips, an "+ add" picker and
  // remove (DELETE link). Built as a SHARED component: the contract is
  // {id, links, theme?, chain?, code?, onChanged}. TCK-0081: chips navigate
  // palette-style (needs `code`), lists longer than five fold behind a
  // `show all N` toggle, and the remove `×` carries a per-id accessible
  // name on a ~24px target. TCK-0093: closed/tombstoned blockers render
  // as satisfied (dimmed + struck), matching the board's open-blocker badge.
  //
  // Wire reality (TCK-0020): link lists are not a wire resource — they
  // ride `task show` as PLAIN ID ARRAYS, and the {id,title} rows exist
  // only in the CLI `links` view. The panel therefore takes the show
  // payload's id arrays verbatim and resolves the target TICKETS itself
  // (one taskShow per unknown id, cached for the panel's life — the id is
  // the anchor, the title is decoration; TCK-0028 reuses the cached rows
  // for the picker's suggestions).
  //
  // Picker (TCK-0028 spec): debounced 200 ms search over GET /api/tasks
  // (both status groups + `q` + `limit=20`; an id-shaped needle also probes
  // the exact id — the one path that can surface a tombstone), keyboard
  // nav (↑↓ + enter), self + per-kind duplicate exclusion (the store's
  // own duplicate guard is per stored edge — an id linked in ANOTHER list
  // stays selectable, which is exactly the cycle-closing add), tombstoned
  // entries dimmed/unselectable with the restore hint, and suggestions
  // first (shared theme, then related) while the query is empty.
  //
  // The API's cycle warning (data.cycle on a `blocks` add that closed a
  // cycle) renders inline VERBATIM in a dismissable amber banner —
  // `⚠ blocks cycle detected: A → B → A`, the TCK-0007 bytes, never
  // re-formatted. Errors (self-link, duplicate, missing ticket) render
  // inline as the server worded them.
  import { linkAdd, linkRemove, type LinkKindName, type LinkChangeData } from "../api/links.ts";
  import { taskShow, tasksList } from "../api/tasks.ts";
  import type { LinkIds, Ticket } from "../api/types.ts";
  import { router } from "../lib/router.svelte.ts";
  import { statusColor } from "../lib/statusColor.ts";
  import {
    buildSuggestions,
    combinePickerEntries,
    isSatisfiedBlocker,
    isTombstone,
    moveActive,
    pickerExcluded,
    type Suggestion,
  } from "../lib/relationsPicker.ts";

  let {
    id,
    links,
    theme = null,
    chain = [],
    code = "",
    onChanged = undefined,
  }: {
    id: string;
    /** The show payload's link id arrays, verbatim (LinkIds). */
    links: LinkIds;
    /** The ticket's theme slug (optional) — powers shared-theme
     * suggestions; hosts without a theme simply get none. */
    theme?: string | null;
    /** The transitive blocked-by path (TCK-0028's GET /chain), direct
     * blocker first — rendered as the `A ← B ← C` line under the
     * blocked-by list; empty (the default) hides it. */
    chain?: string[];
    /** The host project code (TCK-0081) — chips navigate palette-style
     * to `/:code/t/<id>`; hosts without it render inert chips. */
    code?: string;
    /** Host refresh hook — called after every successful mutation. */
    onChanged?: () => void;
  } = $props();

  const LISTS: Array<{ key: keyof LinkIds; label: string; kind: LinkKindName }> = [
    { key: "blocks", label: "blocks", kind: "blocks" },
    { key: "blocked_by", label: "blocked-by", kind: "blocked-by" },
    { key: "related", label: "related", kind: "related" },
  ];

  // TCK-0081: a list longer than CAP folds — the first five chips lead and
  // the rest hide behind a `show all N` toggle (default collapsed on every
  // mount; the shell remounts Detail per navigation anyway). The h4 count
  // keeps reporting the full length.
  const CAP = 5;
  let expandedLists = $state<Record<string, boolean>>({});

  // TCK-0093: a blocked-by chip whose blocker is closed or tombstoned is
  // SATISFIED — it renders dimmed + struck (still navigable, still
  // removable) so the list reads as history, not a live block. Unresolved
  // rows stay neutral. When every direct blocker is satisfied the chain
  // line dims too: the path is topology, not a current block.
  function satisfied(key: keyof LinkIds, entry: string): boolean {
    const row = known[entry];
    return key === "blocked_by" && row !== undefined && row !== null && isSatisfiedBlocker(row);
  }
  let chainSatisfied = $derived(
    links.blocked_by.length > 0 && links.blocked_by.every((entry) => satisfied("blocked_by", entry)),
  );

  function toggleList(key: keyof LinkIds): void {
    expandedLists = { ...expandedLists, [key]: !expandedLists[key] };
  }

  // --- target tickets (id -> row, resolved lazily, kept for life) -----------------------

  let known = $state<Record<string, Ticket | null>>({});
  const resolving = new Set<string>();

  $effect(() => {
    const ids = [...links.blocks, ...links.blocked_by, ...links.related];
    const missing = ids.filter((row) => known[row] === undefined && !resolving.has(row));
    if (missing.length === 0) return;
    for (const row of missing) resolving.add(row);
    void (async () => {
      for (const row of missing) {
        try {
          const data = await taskShow(row);
          known = { ...known, [row]: data.ticket };
        } catch {
          known = { ...known, [row]: null }; // unknown rows never wedge the chip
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
    // The server's `warning` is the CLI line verbatim (one source for the
    // exact bytes); the `cycle` join is the TCK-0025 fallback for older
    // payloads — identical output by construction.
    notice =
      change.warning ??
      (change.cycle ? `⚠ blocks cycle detected: ${change.cycle.join(" → ")}` : null);
  }

  async function addLink(kind: LinkKindName, other: string): Promise<void> {
    if (busy) return;
    busy = true;
    error = null;
    notice = null;
    try {
      renderCycle(await linkAdd(id, kind, other));
      closePicker(); // the one close path that clears the debounce + stales flights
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
  // Monotonic search generation (TCK-0028 Run 3, F3): bumping it on close
  // stales every in-flight search, so a slow reply can never clobber the
  // fresh open's rows (and its pending debounce never fires at all).
  let searchGeneration = 0;
  let activeIndex = $state(0);

  // Suggestions (empty-query lead rows): tickets sharing this ticket's
  // theme (one themed list fetch, cached per open) + the related-linked
  // rows already resolved for the chips.
  let themeMatches = $state<Ticket[]>([]);
  let suggestionsLoading = $state(false);

  let suggestions = $derived(
    buildSuggestions(
      themeMatches,
      links.related.map((row) => known[row]).filter((row): row is Ticket => row !== null && row !== undefined),
      id,
    ),
  );

  /** The visible rows: suggestions lead only while the query is empty. */
  let entries = $derived(combinePickerEntries(suggestions, results, query));

  // Reset the keyboard highlight whenever the list re-forms.
  $effect(() => {
    void entries;
    activeIndex = 0;
  });

  async function loadSuggestions(): Promise<void> {
    if (!theme) return;
    suggestionsLoading = true;
    try {
      const data = await tasksList({ theme: [theme], limit: 20 });
      themeMatches = data.rows;
    } catch {
      themeMatches = []; // suggestions are a nicety, never a blocker
    } finally {
      suggestionsLoading = false;
    }
  }

  function openPicker(): void {
    pickerOpen = true;
    error = null;
    notice = null;
    query = ""; // a fresh open never inherits the last search's needle
    results = [];
    themeMatches = [];
    void loadSuggestions();
    void search("");
  }

  function closePicker(): void {
    pickerOpen = false;
    if (searchTimer !== null) {
      clearTimeout(searchTimer);
      searchTimer = null; // a close inside the debounce window fires nothing
    }
    searchGeneration += 1; // any in-flight search is now stale
    query = "";
    results = [];
    themeMatches = [];
  }

  function onQueryInput(text: string): void {
    query = text;
    if (searchTimer !== null) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void search(text), 200);
  }

  /** True when the entry cannot be added as the current kind (self, the
   * duplicate stored edge) or is a tombstone (the store guard's rule,
   * surfaced up front instead of round-tripped). */
  function entryState(row: Ticket): { disabled: boolean; hint: string } {
    if (isTombstone(row)) {
      return { disabled: true, hint: `deleted — restore it first (\`ticket task ${row.id} restore\`), or list deleted tickets with \`ticket list --all\`` };
    }
    if (row.id === id) return { disabled: true, hint: "this ticket" };
    if (pickerExcluded(row.id, pickerKind, links, id)) {
      return { disabled: true, hint: `already linked as ${pickerKind}` };
    }
    return { disabled: false, hint: row.title };
  }

  /** ↑↓ move the highlight, enter adds it, escape closes the picker. */
  function onSearchKeydown(event: KeyboardEvent): void {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      activeIndex = moveActive(activeIndex, event.key === "ArrowDown" ? 1 : -1, entries.length);
      return;
    }
    if (event.key === "Enter") {
      const entry = entries[activeIndex];
      if (!entry) return;
      event.preventDefault();
      if (!entryState(entry.ticket).disabled) void addLink(pickerKind, entry.ticket.id);
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      closePicker();
    }
  }

  /**
   * Search candidates: both status groups carry `q` (the GET default is
   * open-only; `q` filters titles server-side over the WHOLE project
   * before the 20-row window). The client filter adds the id dimension —
   * `q` is title-only server-side — and an exact-id `task show` probe
   * catches ids whose titles do not mention the needle (and surfaces
   * tombstones, which the lists never list).
   */
  async function search(text: string): Promise<void> {
    const generation = searchGeneration; // this flight's freshness token
    const raw = text.trim();
    const needle = raw.toLowerCase();
    searching = true;
    try {
      const fetches: Promise<Ticket[]>[] = [
        tasksList({ status: ["open"], q: raw || undefined, limit: 20 }).then((data) => data.rows),
        tasksList({ status: ["closed"], q: raw || undefined, limit: 20 }).then((data) => data.rows),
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
      // Stale flight (closed — or closed and reopened — since dispatch):
      // its rows must not clobber whatever the picker shows now.
      if (generation !== searchGeneration) return;
      results = merged
        .filter(
          (row) =>
            !needle ||
            row.id.toLowerCase().includes(needle) ||
            row.title.toLowerCase().includes(needle),
        )
        .slice(0, 10);
    } catch {
      if (generation === searchGeneration) results = [];
    } finally {
      if (generation === searchGeneration) searching = false;
    }
  }
</script>

<div class="relations" data-testid="relations-panel">
  <h3>
    links
    <button
      type="button"
      data-testid="relations-add"
      aria-expanded={pickerOpen}
      onclick={pickerOpen ? closePicker : openPicker}
    >
      {pickerOpen ? "close" : "+ add"}
    </button>
  </h3>

  {#if notice}
    <p class="cycle" data-testid="cycle-warning">
      <!-- The verbatim bytes live in their own element so tests can pin
           them byte-exactly next to the dismiss control. -->
      <span data-testid="cycle-warning-text">{notice}</span>
      <button
        type="button"
        data-testid="cycle-warning-dismiss"
        title="dismiss the cycle warning"
        onclick={() => (notice = null)}
      >
        ×
      </button>
    </p>
  {/if}
  {#if error}
    <p class="error" data-testid="links-error">{error}</p>
  {/if}

  {#if links.blocks.length + links.blocked_by.length + links.related.length === 0}
    <!-- TCK-0083: a bare `none` line per list is zero-information noise
         (the TCK-0052 zero-chip precedent) — empty groups stay home, and
         an all-empty panel invites instead. -->
    <p class="empty" data-testid="relations-empty">
      no links yet — + add to link this ticket as blocks, blocked-by, or related
    </p>
  {/if}

  {#each LISTS as list (list.key)}
    <!-- A group renders only when it has something to say — chips, or
         (blocked-by only) the transitive chain line. -->
    {#if links[list.key].length > 0 || (list.key === "blocked_by" && chain.length > 0)}
      <section class="group" data-testid="relations-{list.key}">
        <h4>
          {list.label}{#if links[list.key].length > 0}<span class="count">{links[list.key].length}</span>{/if}
        </h4>
        <ul>
          {#each (expandedLists[list.key] ? links[list.key] : links[list.key].slice(0, CAP)) as entry (entry)}
            <li>
              <!-- TCK-0081: the chip IS the navigation (the similar-panel
                   row contract) — one click opens the target ticket; the
                   full `id · title` rides the tooltip. Inert when the host
                   passes no project code (unit mounts). -->
              <button
                type="button"
                class="chip"
                class:satisfied={satisfied(list.key, entry)}
                data-testid="relations-chip"
                data-id={entry}
                data-satisfied={satisfied(list.key, entry) ? "" : undefined}
                title={(known[entry]?.title ? `${entry} · ${known[entry].title}` : entry) +
                  (satisfied(list.key, entry) ? ` — ${known[entry]?.deleted_at ? "deleted" : known[entry]?.status}, no longer blocking` : "")}
                onclick={() => {
                  if (code) router.go(`/${code}/t/${entry}`);
                }}
              >
                {#if known[entry]?.status}
                  <span
                    class="dot"
                    style={`--st:${statusColor(known[entry]!.status)}`}
                    aria-hidden="true"
                  ></span>
                {/if}
                <span class="chip-text">
                  {entry}{known[entry]?.title ? ` · ${known[entry]?.title}` : ""}
                </span>
              </button>
              <button
                type="button"
                class="remove"
                data-testid="relations-remove"
                data-id={entry}
                disabled={busy}
                aria-label={`remove link ${entry}`}
                title="remove this link"
                onclick={() => void removeLink(list.kind, entry)}
              >
                ×
              </button>
            </li>
          {/each}
        </ul>
        {#if links[list.key].length > CAP}
          <button
            type="button"
            class="more"
            data-testid="relations-toggle"
            onclick={() => toggleList(list.key)}
          >
            {expandedLists[list.key] ? "show less" : `show all ${links[list.key].length}`}
          </button>
        {/if}
        {#if list.key === "blocked_by" && chain.length > 0}
          <p
            class="chain"
            class:satisfied={chainSatisfied}
            data-testid="chain-line"
            data-satisfied={chainSatisfied ? "" : undefined}
            title={chainSatisfied
              ? "the transitive blocked-by path (first found) — every direct blocker is closed, nothing blocks now"
              : "the transitive blocked-by path (first found)"}
          >
            blocked by {chain.join(" ← ")}
          </p>
        {/if}
      </section>
    {/if}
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
          placeholder="id or title (↑↓ · enter)"
          value={query}
          oninput={(event) => onQueryInput(event.currentTarget.value)}
          onkeydown={onSearchKeydown}
        />
      </label>
      <ul class="results" data-testid="relations-picker-results">
        {#if searching && results.length === 0 && query.trim().length > 0}
          <li class="none">searching…</li>
        {:else if entries.length === 0}
          <li class="none">{suggestionsLoading ? "loading suggestions…" : "no candidates"}</li>
        {/if}
        {#each entries as entry, index (entry.ticket.id)}
          {@const state = entryState(entry.ticket)}
          <li>
            <button
              type="button"
              data-testid="relations-picker-result"
              data-id={entry.ticket.id}
              data-suggested={entry.why ?? undefined}
              class:active={index === activeIndex}
              class:tombstone={isTombstone(entry.ticket)}
              disabled={busy || state.disabled}
              title={state.hint}
              onclick={() => void addLink(pickerKind, entry.ticket.id)}
            >
              {entry.ticket.id} · {entry.ticket.title}{entry.why ? ` · ${entry.why}` : ""}{isTombstone(entry.ticket) ? " (deleted)" : ""}{entry.ticket.status === "done" || entry.ticket.status === "canceled" ? " (closed)" : ""}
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
  /* TCK-0081: the chip is a BUTTON now (navigation) wearing the same
     skin — flex so the status dot and the ellipsized text share the row. */
  .chip {
    align-items: center;
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    cursor: pointer;
    display: inline-flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
    max-width: 100%;
    min-width: 0;
    overflow: hidden;
    padding: 2px var(--tk-space-2);
    text-align: left;
  }
  .chip:hover,
  .chip:focus-visible {
    border-color: var(--tk-accent);
  }
  .chip .dot {
    background: var(--st);
    border-radius: 50%;
    flex: 0 0 auto;
    height: 7px;
    width: 7px;
  }
  .chip .chip-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* TCK-0093: a satisfied blocker (closed/tombstoned) — dimmed + struck,
     the similar panel's "already linked" dim, still a live control. */
  .chip.satisfied {
    color: var(--tk-text-muted);
    opacity: 0.7;
  }
  .chip.satisfied .chip-text {
    text-decoration: line-through;
  }
  /* The remove `×`: a ~24px square (touch floor) with a per-id accessible
     name; the danger hover stays the only red in the group. */
  .remove {
    align-items: center;
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    display: inline-flex;
    flex: 0 0 auto;
    font: inherit;
    height: 24px;
    justify-content: center;
    width: 24px;
  }
  .remove:hover:not(:disabled) {
    color: var(--tk-danger);
  }
  .remove:disabled {
    cursor: default;
    opacity: 0.55;
  }
  /* The `show all N` / `show less` fold (TCK-0081) — quiet text button. */
  .more {
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0;
    text-align: left;
  }
  .more:hover {
    color: var(--tk-text);
  }
  .none {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  /* TCK-0083: the all-empty invitation (the lists' `none` lines are gone;
     the picker's `none` rows keep the class above). */
  .empty {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .chain {
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .chain.satisfied {
    opacity: 0.6;
  }
  .cycle {
    align-items: baseline;
    background: color-mix(in srgb, var(--tk-status-doing) 12%, transparent);
    border: 1px solid var(--tk-status-doing);
    border-radius: var(--tk-radius);
    color: var(--tk-status-doing);
    display: flex;
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    justify-content: space-between;
    margin: 0;
    overflow-wrap: anywhere;
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  .cycle button {
    background: none;
    border: none;
    color: inherit;
    cursor: pointer;
    font: inherit;
    padding: 0;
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
  .results button:hover:enabled,
  .results button.active {
    background: var(--tk-surface);
  }
  .results button.active {
    outline: 1px solid var(--tk-accent);
  }
  .results button:disabled {
    color: var(--tk-text-muted);
    cursor: default;
    opacity: 0.6;
  }
  .results button.tombstone {
    opacity: 0.5;
    text-decoration: line-through;
  }
</style>
