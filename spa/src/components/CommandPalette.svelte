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
  // hits jump as well, labelled "body match" (TCK-0055, audit J9) — or
  // "report match", which opens the report tab (TCK-071v).
  //
  // Ids (TCK-0094, TCK-9hkw): FTS never indexes them, so a query that may
  // name some (lib/paletteLookup.ts) is also sent to GET /api/lookup, which
  // finds tickets and questions of any project by their whole id or its
  // start. Whole and written-out ids are the first rows, so Enter jumps;
  // what an ordinary word happens to be the start of comes last ("By id").
  //
  // A phrase is also searched by meaning (TCK-1qaa, lib/paletteMeaning.ts):
  // a flight of its own, after the others', whose rows come last and are
  // shown only for the query the other rows answer. Without the engine they
  // are word matches, and SimilarityNotice says why.
  //
  // The project's documents (TCK-k59a) are matched here, by path and title,
  // over the Docs pages' own list, fetched again by the first letter typed.
  //
  // The list is `sections`, in order; each is rows of one flat, keyed list
  // that the arrow keys walk. A new kind of result is a section of its own.
  import { untrack } from "svelte";
  import { lookup, type LookupRow } from "../api/lookup.ts";
  import type { DocEntry, DocList } from "../api/projectDocs.ts";
  import { projectsList, search, themesList } from "../api/registry.ts";
  import { similarSearch, type MeaningData, type MeaningRow } from "../api/similarity.ts";
  import type { ProjectRow, SearchRow, Template, ThemeRow } from "../api/types.ts";
  import { SERVER_Q_MIN } from "../lib/boardFilters.ts";
  import { docHref, nameOf } from "../lib/docLinks.ts";
  import { help } from "../lib/help.svelte.ts";
  import { buildPaletteCommands, type PaletteCommand } from "../lib/paletteCommands.svelte.ts";
  import { router } from "../lib/router.svelte.ts";
  import { closePalette, palette } from "../lib/palette.svelte.ts";
  import { mayNameIds } from "../lib/paletteLookup.ts";
  import { MEANING_MAX, wantsMeaning } from "../lib/paletteMeaning.ts";
  import { matchDocs } from "../lib/projectDocs.ts";
  import { refreshDocList, useDocList } from "../lib/projectDocs.svelte.ts";
  import { loadTemplates } from "../lib/templates.ts";
  import SimilarityNotice from "./SimilarityNotice.svelte";
  import SnippetText from "./SnippetText.svelte";
  import StatusBadge from "./StatusBadge.svelte";
  import { projectKey, useQuery, type QueryEntry } from "../state/queries.svelte.ts";

  /** The route's project; null on the cross-project inbox (TCK-st5d), where
   * there are commands and ids (TCK-9hkw) but no tickets to search. */
  let { code }: { code: string | null } = $props();

  // Captured once (the shell keys the palette by project).
  const projectCode = untrack(() => code);

  let query = $state("");
  let rows = $state<SearchRow[]>([]);
  // TCK-9hkw: what the query's ids name.
  let idHits = $state<LookupRow[]>([]);
  // The highlighted row, by key so that rows landing above it do not move
  // it; null or gone = the first. `chosen`: it was picked with the arrows.
  let activeKey = $state<string | null>(null);
  let chosen = false;
  let busy = $state(false);
  let inputEl: HTMLInputElement | undefined = $state();

  // The registry's dynamic rows read the SAME cache entries the switcher
  // (projects) and the board/themes view (themes) mount — shared keys,
  // so opening the palette costs no extra fetches where those live.
  const projects = useQuery<ProjectRow[]>("/api/projects", projectsList);
  const themes =
    projectCode === null ? null : useQuery<ThemeRow[]>(projectKey(projectCode, "/api/themes"), themesList);

  // TCK-e97g: asked for by each opening.
  let templates = $state<QueryEntry<Template[]> | null>(null);
  $effect(() => {
    if (!palette.open || projectCode === null) return;
    templates = untrack(() => loadTemplates(projectCode));
  });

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
      idHits = [];
      flight += 1; // an in-flight search must not repopulate a closed palette
      if (searchTimer) clearTimeout(searchTimer); // …nor a debounce that fires after close
      searchTimer = null;
      inflight = null;
      settledQuery = "";
      busy = false;
      activeKey = null;
      chosen = false;
      bodyFallback = false;
      dropMeaning();
      docsAsked = false;
    }
  });

  let commands = $derived(
    buildPaletteCommands(projectCode, {
      projects: projects.data,
      themes: themes?.data,
      templates: templates?.data,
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
  let settledQuery = $state("");
  let inflight: Promise<void> | null = null;

  /** The lookup takes a text, not a document: enough for any paste. */
  const LOOKUP_MAX = 4000;

  /** What the ids in `text` name. A miss (or any error) is simply no row;
   * the palette never shows an error surface. */
  async function findIds(text: string): Promise<LookupRow[]> {
    if (!mayNameIds(text)) return [];
    try {
      return await lookup(text.slice(0, LOOKUP_MAX), projectCode);
    } catch {
      return [];
    }
  }

  async function findText(text: string): Promise<{ found: SearchRow[]; fallback: boolean }> {
    const none = { found: [], fallback: false };
    if (projectCode === null || text.length < 2) return none;
    try {
      const found = await search(text, "title", 8);
      if (found.length > 0 || text.length < SERVER_Q_MIN) return { found, fallback: false };
      return { found: await search(text, "all", 8), fallback: true };
    } catch {
      return none; // palette jumps degrade silently — never an error surface
    }
  }

  async function runSearch(text: string): Promise<void> {
    const mine = ++flight;
    const trimmed = text.trim();
    busy = mayNameIds(trimmed) || (projectCode !== null && trimmed.length >= 2);
    const [hits, { found, fallback }] = await Promise.all([findIds(trimmed), findText(trimmed)]);
    if (mine !== flight) return; // a newer query (or a close) owns the list
    settledQuery = trimmed;
    idHits = hits;
    rows = found;
    bodyFallback = fallback && rows.length > 0;
    busy = false;
  }

  // --- the search by meaning ------------------------------------------------------

  /** Rows shown; a few more are asked for, as listed tickets are left out. */
  const MEANING_ROWS = 5;

  let meaning = $state<{ query: string; data: MeaningData } | null>(null);
  let meaningBusy = $state(false);
  let meaningFlight = 0;
  let meaningTimer: ReturnType<typeof setTimeout> | null = null;

  function dropMeaning(): void {
    meaningFlight += 1;
    if (meaningTimer) clearTimeout(meaningTimer);
    meaningTimer = null;
    meaning = null;
    meaningBusy = false;
  }

  async function findMeaning(text: string): Promise<void> {
    const mine = ++meaningFlight;
    try {
      const data = await similarSearch(text.slice(0, MEANING_MAX), MEANING_ROWS + 8);
      if (mine === meaningFlight) meaning = { query: text, data };
    } catch {
      // Degrades like the other rows: none, and no error.
    }
    if (mine === meaningFlight) meaningBusy = false;
  }

  function scheduleMeaning(text: string): void {
    meaningFlight += 1;
    if (meaningTimer) clearTimeout(meaningTimer);
    meaningTimer = null;
    meaningBusy = projectCode !== null && wantsMeaning(text);
    if (!meaningBusy) return;
    meaningTimer = setTimeout(() => {
      meaningTimer = null;
      void findMeaning(text);
    }, 300);
  }

  let shownMeaning = $derived(meaning?.query === settledQuery ? meaning.data : null);
  // The notice stays while one phrase turns into the next.
  let meaningReason = $derived(wantsMeaning(query) ? (meaning?.data.reason ?? null) : null);

  // --- the documents --------------------------------------------------------------

  const DOC_ROWS = 6;
  let docList = $state.raw<QueryEntry<DocList> | null>(null);
  /** Fetched since the palette opened. */
  let docsAsked = false;

  function askDocs(text: string): void {
    if (projectCode === null || docsAsked || text.trim() === "") return;
    docsAsked = true;
    docList = useDocList(projectCode);
    if (docList.data !== undefined && !docList.loading) refreshDocList(projectCode);
  }

  let docs = $derived.by((): DocEntry[] => {
    const files: unknown = docList?.data?.files;
    if (!Array.isArray(files)) return [];
    return matchDocs((files as DocEntry[]).filter((file) => !file.excluded), query).slice(0, DOC_ROWS);
  });

  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  function onInput(value: string): void {
    query = value;
    activeKey = null;
    chosen = false;
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      searchTimer = null;
      inflight = runSearch(value);
    }, 160);
    scheduleMeaning(value.trim());
    askDocs(value);
  }

  type Row = { key: string } & (
    | { kind: "id"; hit: LookupRow }
    | { kind: "command"; command: PaletteCommand }
    | { kind: "doc"; doc: DocEntry }
    | { kind: "text"; row: SearchRow }
    | { kind: "meaning"; row: MeaningRow }
  );
  interface Section {
    id: string;
    label?: string;
    rows: Row[];
  }

  const idRow = (hit: LookupRow): Row => ({ kind: "id", key: `id:${hit.project}/${hit.id}`, hit });

  // A ticket is listed once: by its id when that is what was asked for,
  // else by its text, else by its meaning.
  let sections = $derived.by((): Section[] => {
    const ids = idHits.filter((hit) => hit.match !== "word");
    const asked = new Set(ids.map((hit) => hit.id));
    const text = rows.filter((row) => !asked.has(row.id));
    const listed = new Set(text.map((row) => row.id));
    const words = idHits.filter((hit) => hit.match === "word" && !listed.has(hit.id));
    for (const hit of idHits) listed.add(hit.id);
    const close = (shownMeaning?.rows ?? []).filter((row) => !listed.has(row.id)).slice(0, MEANING_ROWS);
    return [
      { id: "ids", rows: ids.map(idRow) },
      {
        id: "commands",
        rows: filteredCommands.map((command): Row => ({ kind: "command", key: `command:${command.id}`, command })),
      },
      {
        id: "docs",
        label: "Documents",
        rows: docs.map((doc): Row => ({ kind: "doc", key: `doc:${doc.path}`, doc })),
      },
      // Named only below another name: they are what a palette lists.
      { id: "text", label: docs.length > 0 ? "Tickets" : undefined, rows: text.map((row): Row => ({ kind: "text", key: `text:${row.id}`, row })) },
      { id: "words", label: "By id", rows: words.map(idRow) },
      {
        id: "meaning",
        label: shownMeaning?.engine === "fts" ? "Matching words" : "By meaning",
        rows: close.map((row): Row => ({ kind: "meaning", key: `meaning:${row.id}`, row })),
      },
    ].filter((section) => section.rows.length > 0);
  });
  let flat = $derived(sections.flatMap((section) => section.rows));
  let active = $derived(Math.max(0, flat.findIndex((row) => row.key === activeKey)));

  function move(delta: 1 | -1): void {
    if (flat.length === 0) return;
    const { key } = flat[(active + delta + flat.length) % flat.length]!;
    activeKey = key;
    chosen = true;
    document.getElementById(optionId(key))?.scrollIntoView?.({ block: "nearest" });
  }

  /**
   * Enter acts on the CURRENT query (TCK-0094 follow-up). The rows may
   * still answer the previous one — "number 1" listed KITE-0001, then
   * "7⏎" inside the debounce jumped to KITE-0001. When they are stale:
   * a command that is highlighted runs at once (commands filter
   * synchronously) unless an id row may still come above it and it was not
   * chosen with the arrows; otherwise the pending debounce is flushed, its
   * flight awaited, and the chosen row if it is still there, else the FIRST
   * row of the fresh layout runs — nothing when there is none, or when the
   * query changed / the palette closed meanwhile.
   */
  async function submit(): Promise<void> {
    const current = query.trim();
    if (current === settledQuery) {
      execute(flat[active]);
      return;
    }
    const row = flat[active];
    if (row?.kind === "command" && (chosen || !mayNameIds(current))) {
      execute(row);
      return;
    }
    if (searchTimer) {
      clearTimeout(searchTimer);
      searchTimer = null;
      inflight = runSearch(query);
    }
    await inflight;
    if (!palette.open || query.trim() !== current || settledQuery !== current) return;
    execute(flat[chosen ? active : 0]);
  }

  function execute(row: Row | undefined): void {
    if (row?.kind === "id") {
      const page = row.hit.kind === "question" ? "q" : "t";
      router.go(`/${row.hit.project}/${page}/${encodeURIComponent(row.hit.id)}`);
    } else if (row?.kind === "command") {
      row.command.run();
    } else if (row?.kind === "doc") {
      router.go(docHref(projectCode ?? "", row.doc.path));
    } else if (row) {
      const { id } = row.row;
      const tab = row.kind === "text" && inReport(row.row) ? "?tab=report" : "";
      router.go(`/${id.slice(0, id.lastIndexOf("-"))}/t/${encodeURIComponent(id)}${tab}`);
    }
    if (row) closePalette();
  }

  /** The hit a row shows. TCK-0095: its snippet is the raw `«…»`-marked
   * one — SnippetText renders the hits. */
  function shownHit(row: SearchRow): SearchRow["hits"][number] | undefined {
    return row.hits.find((hit) => hit.source === "title") ?? row.hits[0];
  }

  const inReport = (row: SearchRow): boolean => shownHit(row)?.source === "report";

  // AT wiring: the input is a combobox whose options live in the listbox
  // below; aria-activedescendant names the highlighted row's id.
  const LIST_ID = "palette-listbox";
  const optionId = (key: string): string => `palette-${key}`;
  let activeDescendant = $derived(flat[active] && optionId(flat[active]!.key));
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
        placeholder={projectCode === null
          ? "Jump to an id, or type a command…"
          : "Jump to a ticket, or type a command…"}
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
      <div class="list" role="listbox" id={LIST_ID} aria-label="results" data-testid="palette-list">
        {#each sections as section (section.id)}
          <ul role={section.label ? "group" : "presentation"} aria-label={section.label} data-section={section.id}>
            {#if section.label}
              <li class="heading" role="presentation">{section.label}</li>
            {/if}
            {#each section.rows as row (row.key)}
              {@const on = row === flat[active]}
              <li role="option" id={optionId(row.key)} class:active={on} aria-selected={on}>
                <button
                  type="button"
                  data-testid={row.kind === "command" ? "palette-command" : row.kind === "doc" ? "palette-doc" : "palette-result"}
                  data-id={row.kind === "id" ? row.hit.id : "row" in row ? row.row.id : undefined}
                  data-match={row.kind === "id" ? "id" : undefined}
                  onpointerenter={() => (activeKey = row.key)}
                  onclick={() => execute(row)}
                >
                  {#if row.kind === "id"}
                    <span class="mono">{row.hit.id}</span>
                    <span class="snippet">{row.hit.title}</span>
                    {#if row.hit.project !== projectCode?.toUpperCase()}<span class="hint project">{row.hit.project}</span>{/if}
                    {#if row.hit.kind === "question"}
                      <span class="hint">{row.hit.status} question</span>
                    {:else}
                      <StatusBadge status={row.hit.status} />
                    {/if}
                  {:else if row.kind === "command"}
                    <span class="label">{row.command.label}</span>
                    {#if row.command.hint}<span class="hint">{row.command.hint}</span>{/if}
                  {:else if row.kind === "doc"}
                    <span class="label doc">{row.doc.title ?? nameOf(row.doc.path)}</span>
                    <span class="hint doc-path">{row.doc.path}</span>
                  {:else if row.kind === "meaning"}
                    <span class="mono">{row.row.id}</span>
                    <span class="snippet">{row.row.title}</span>
                    <StatusBadge status={row.row.status} />
                  {:else}
                    <span class="mono">{row.row.id}</span>
                    <span class="snippet"><SnippetText text={shownHit(row.row)?.snippet ?? ""} /></span>
                    {#if bodyFallback}<span class="hint">{inReport(row.row) ? "report match" : "body match"}</span>{/if}
                  {/if}
                </button>
              </li>
            {/each}
          </ul>
        {/each}
        {#if flat.length === 0 && !busy}
          <p class="none" data-testid="palette-empty">
            {meaningBusy
              ? "Searching by meaning…"
              : projectCode === null
              ? "No command or id matches"
              : query.trim().length >= 2
                ? "No tickets match"
                : "Type to jump — ⌘K closes"}
          </p>
        {/if}
      </div>
      {#if meaningReason}
        <div class="similarity">
          <SimilarityNotice
            reason={meaningReason}
            onReady={() => void findMeaning(query.trim())}
            onPress={() => inputEl?.focus()}
          />
        </div>
      {/if}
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
  .list {
    display: flex;
    flex-direction: column;
    /* dvh (TCK-0078 F6): the virtual keyboard shrinks the honest
       viewport — the list follows instead of overflowing under it. */
    max-height: 46vh;
    max-height: 46dvh;
    overflow-y: auto;
    padding: var(--tk-space-1);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .heading {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs, 11px);
    padding: var(--tk-space-2) var(--tk-space-2) 0;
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
    white-space: nowrap;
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
  .hint {
    white-space: nowrap;
  }
  .doc,
  .doc-path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .doc {
    flex: 1 1 auto;
  }
  .doc-path {
    flex: 0 1 auto;
    font-family: var(--tk-font-mono);
    margin-left: auto;
  }
  .project {
    font-family: var(--tk-font-mono);
  }
  .none {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    padding: var(--tk-space-3);
  }
  .similarity {
    padding: var(--tk-space-1) var(--tk-space-4) var(--tk-space-2);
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
