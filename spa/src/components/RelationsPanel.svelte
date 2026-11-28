<script lang="ts">
  // RelationsPanel (TCK-0025, upgraded by TCK-0028) — the three link lists
  // (blocks / blocked-by / related) with title chips, an "+ add" picker and
  // remove (DELETE link). Built as a SHARED component: the contract is
  // {id, links, theme?, chain?, code?, onChanged}. TCK-0081: chips navigate
  // palette-style (needs `code`; links since TCK-hr1p), lists longer than five fold behind a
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
  //
  // TCK-0116 (parent tickets): a single Parent row (chip + Change + remove
  // — a change is the server's replace), a Children group (status dots,
  // an `n/m done` heading, the same fold after five, `+ New child` (on a
  // ticket without children: the card menu / palette — no empty group), a
  // "Show children" link to the board's `?parent=` filter), the picker's
  // fourth kind ("Parent of this ticket" — own children excluded up front,
  // deeper cycles refused by the server inline), and a one-line mismatch
  // banner when this ticket's status differs from what its children
  // suggest, with a one-click fix. Parent link ops hand their advisory
  // hints to the host (`onHints` → the host's toast with a fix button).
  //
  // TCK-p3gf: an open ticket starts with one line saying whether it can
  // start and what holds it back, from the server's readiness reasons — the
  // inherited blockers are in no list below. A ticket with no links and
  // nothing in its way gets no line.
  //
  // TCK-c04z: `readonly` (a soft-deleted ticket) keeps every chip and its
  // navigation but offers no write: no + Add, picker, remove, Change,
  // + New child or mismatch fix.
  import { cycleText, linkAdd, linkRemove, type LinkKindName } from "../api/links.ts";
  import { taskShow, tasksList } from "../api/tasks.ts";
  import type { LinkIds, NotReadyReason, Ticket } from "../api/types.ts";
  import type { FamilyRef } from "../api/types.ts";
  import { untrack } from "svelte";
  import { lastLane } from "../lib/lastView.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { consumeParentPicker, relationsCommands } from "../lib/relationsCommands.svelte.ts";
  import { hintsOf, isClosedStatus, openChildrenFirst, suggestedStatus } from "../lib/parents.ts";
  import { blockersOf, blockerText, blockingQuestionsOf, questionsText, waitingOn } from "../lib/readiness.ts";
  import { statusColor } from "../lib/statusColor.ts";
  import {
    buildSuggestions,
    combinePickerEntries,
    isSatisfiedBlocker,
    isOwnChild,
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
    parent = null,
    children = [],
    status = null,
    onHints = undefined,
    onSetStatus = undefined,
    onNewChild = undefined,
    readonly = false,
    notReady = undefined,
  }: {
    id: string;
    /** The show payload's link id arrays, verbatim (LinkIds). */
    links: LinkIds;
    /** The ticket's theme slug (optional) — powers shared-theme
     * suggestions; hosts without a theme simply get none. */
    theme?: string | null;
    /** The transitive blocked-by path (TCK-0028's GET /chain), direct
     * blocker first — rendered as the `A ← B ← C` line under the
     * blocked-by list; empty (the default) or one hop (TCK-0099: the
     * chip already says it) hides it. */
    chain?: string[];
    /** The host project code (TCK-0081) — chips navigate palette-style
     * to `/:code/t/<id>`; hosts without it render inert chips. */
    code?: string;
    /** Host refresh hook — called after every successful mutation. */
    onChanged?: () => void;
    /** TCK-0116: the show payload's parent (shown even when tombstoned)
     * and live children (`num` order). */
    parent?: FamilyRef | null;
    children?: FamilyRef[];
    /** TCK-0116: this ticket's (effective) status — drives the mismatch
     * banner against the children's suggestion. */
    status?: string | null;
    /** TCK-0116: a link op's response carried parent hints — the host
     * toasts them with a fix button. */
    onHints?: (data: unknown) => void;
    /** TCK-0116: the mismatch banner's fix (the host's status PATCH). */
    onSetStatus?: (status: string) => void;
    /** TCK-0116: `+ New child` — the host opens the composer preset. */
    onNewChild?: () => void;
    /** TCK-c04z: a deleted ticket — chips navigate, nothing writes. */
    readonly?: boolean;
    /** TCK-p3gf: the show payload's `not_ready`: the strip above the
     * lists. Hosts without it get none. */
    notReady?: NotReadyReason[];
  } = $props();

  /** A chip's link; none without a project (the chip is then inert). */
  const ticketHref = (ticket: string): string | undefined =>
    code ? `/${code}/t/${encodeURIComponent(ticket)}` : undefined;

  /** A plain click on a chip routes in-app; the rest is the browser's. */
  function follow(event: MouseEvent & { currentTarget: HTMLAnchorElement }): void {
    const href = event.currentTarget.getAttribute("href");
    if (href === null || !isPlainClick(event)) return;
    event.preventDefault();
    router.go(href);
  }

  /** The tickets under this one, on Board or List — whichever was last. */
  const childrenHref = (project: string): string =>
    `/${project}/${lastLane(project)}?parent=${encodeURIComponent(id)}`;

  type ListKey = "blocks" | "blocked_by" | "related";

  const LISTS: Array<{ key: ListKey; label: string; kind: LinkKindName }> = [
    // TCK-0101: sentence-case headings; `kind` stays the CLI's spelling.
    { key: "blocks", label: "Blocks", kind: "blocks" },
    { key: "blocked_by", label: "Blocked by", kind: "blocked-by" },
    { key: "related", label: "Related", kind: "related" },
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
  function satisfied(key: ListKey | "children", entry: string): boolean {
    const row = known[entry];
    return key === "blocked_by" && row !== undefined && row !== null && isSatisfiedBlocker(row);
  }
  // TCK-0099: the chain line renders only for a TRANSITIVE path (length
  // > 1) — a one-hop chain is exactly the direct chip above it.
  let transitive = $derived(chain.length > 1);
  let chainSatisfied = $derived(
    links.blocked_by.length > 0 && links.blocked_by.every((entry) => satisfied("blocked_by", entry)),
  );

  function toggleList(key: ListKey | "children"): void {
    expandedLists = { ...expandedLists, [key]: !expandedLists[key] };
  }

  // --- parent / children (TCK-0116) ---------------------------------------------------

  let childrenDone = $derived(children.filter((row) => isClosedStatus(row.status)).length);
  let suggestion = $derived(suggestedStatus(children.map((row) => row.status)));
  let mismatch = $derived(
    children.length > 0 && suggestion !== null && status !== null && status !== suggestion,
  );
  // TCK-zshp: open children lead, closed ones follow (each in wire order).
  let orderedChildren = $derived(openChildrenFirst(children));
  let shownChildren = $derived(expandedLists.children ? orderedChildren : orderedChildren.slice(0, CAP));

  let linkCount = $derived(
    links.blocks.length + links.blocked_by.length + links.related.length + children.length + (parent ? 1 : 0),
  );

  // --- readiness strip (TCK-p3gf) -------------------------------------------------------

  let strip = $derived.by(() => {
    if (readonly || notReady === undefined || status === null || isClosedStatus(status)) return null;
    if (notReady.length === 0 && linkCount === 0) return null;
    const ticket = { not_ready: notReady };
    const blockers = blockersOf(ticket);
    const questions = blockingQuestionsOf(ticket);
    const held = blockers.length + questions.length > 0;
    // A holder alone is the status row's to say: nothing else is in the way.
    const clear = held ? null : notReady.length === 0 ? "Ready to start" : linkCount > 0 ? "Not blocked" : null;
    return held || clear ? { blockers, questions, waiting: waitingOn(questions), clear } : null;
  });

  // "Set parent…" from the card menu / palette: open the picker on the
  // Parent kind once this panel is the one asked for.
  $effect(() => {
    if (relationsCommands.pickParentFor === null) return;
    untrack(() => {
      if (consumeParentPicker(id) && !readonly) openPicker("parent");
    });
  });
  // A delete arriving while the picker is open closes it.
  $effect(() => {
    if (readonly) untrack(() => closePicker());
  });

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

  async function addLink(kind: LinkKindName, other: string): Promise<void> {
    if (busy || readonly) return;
    busy = true;
    error = null;
    notice = null;
    try {
      const change = await linkAdd(id, kind, other);
      notice = cycleText(change);
      closePicker(); // the one close path that clears the debounce + stales flights
      onChanged?.();
      if (hintsOf(change).length > 0) onHints?.(change);
    } catch (cause) {
      error = (cause as Error).message;
    } finally {
      busy = false;
    }
  }

  async function removeLink(kind: LinkKindName, other: string, from: string = id): Promise<void> {
    if (busy || readonly) return;
    busy = true;
    error = null;
    notice = null;
    try {
      // `from` differs only for a child's × (TCK-0116): the parent edge
      // lives on the CHILD's route.
      const change = await linkRemove(from, kind, other);
      onChanged?.();
      if (hintsOf(change).length > 0) onHints?.(change);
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

  function openPicker(kind?: LinkKindName): void {
    if (kind) pickerKind = kind;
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
      return {
        disabled: true,
        hint: pickerKind === "parent" ? "already this ticket's parent" : `already linked as ${pickerKind}`,
      };
    }
    if (pickerKind === "parent" && isOwnChild(row.id, links)) {
      return { disabled: true, hint: "a child of this ticket — it cannot also be its parent" };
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
      if (/^[A-Za-z][A-Za-z0-9-]*-[0-9A-Za-z]+$/.test(raw)) {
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
  <h3 class="tk-section-label">
    Links
    {#if !readonly}
      <button
        type="button"
        class="tk-btn tk-btn-secondary tk-btn-sm"
        data-testid="relations-add"
        aria-expanded={pickerOpen}
        onclick={pickerOpen ? closePicker : () => openPicker()}
      >
        {pickerOpen ? "Close" : "+ Add"}
      </button>
    {/if}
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

  {#if strip}
    <p class="readiness" data-testid="relations-readiness">
      {#if strip.blockers.length > 0}
        <span class="blocked">Blocked by</span>
        {#each strip.blockers as blocker (`${blocker.blocker} ${blocker.via ?? ""}`)}
          <span class="by">
            <a
              class="chip"
              href={ticketHref(blocker.blocker)}
              draggable="false"
              data-testid="readiness-blocker"
              data-id={blocker.blocker}
              title={blockerText(blocker)}
              onclick={follow}>{blocker.blocker}</a
            >{#if blocker.via}<span class="via">{" "}via {blocker.via}</span>{/if}
          </span>
        {/each}
      {/if}
      {#if strip.waiting}
        <span
          class="waiting"
          class:agent={strip.waiting === "agent"}
          data-testid="readiness-waiting"
          title={questionsText(strip.questions)}>Waiting on {strip.waiting}</span
        >
      {/if}
      {#if strip.clear}<span class="clear">{strip.clear}</span>{/if}
    </p>
  {/if}

  {#if mismatch && suggestion && !readonly}
    <!-- TCK-0116: the parent's one-line mismatch banner — the children
         suggest another status; one click applies it (status stays
         manual: nothing moves until the human says so). -->
    <p class="mismatch" data-testid="parent-mismatch">
      <span>Children suggest <strong>{suggestion}</strong> — this ticket is in {status}.</span>
      {#if onSetStatus}
        <button
          type="button"
          class="tk-btn tk-btn-secondary tk-btn-sm"
          data-testid="parent-mismatch-fix"
          onclick={() => onSetStatus?.(suggestion!)}
        >
          Move to {suggestion}
        </button>
      {/if}
    </p>
  {/if}

  {#if parent}
    <!-- TCK-0116: the single Parent row — chip (navigates), Change (the
         picker on the Parent kind; picking replaces), × (unlink). -->
    <section class="group" data-testid="relations-parent">
      <h4 class="tk-field-label">Parent</h4>
      <ul>
        <li>
          <a
            class="chip"
            href={ticketHref(parent.id)}
            draggable="false"
            data-testid="relations-parent-chip"
            data-id={parent.id}
            title={`${parent.id} · ${parent.title} — ${parent.status}`}
            onclick={follow}
          >
            <span class="dot" style={`--st:${statusColor(parent.status)}`} aria-hidden="true"></span>
            <span class="chip-text">{parent.id} · {parent.title}</span>
          </a>
          {#if !readonly}
            <span class="row-actions">
              <button
                type="button"
                class="tk-btn tk-btn-ghost tk-btn-sm"
                data-testid="relations-parent-change"
                disabled={busy}
                onclick={() => openPicker("parent")}
              >
                Change
              </button>
              <button
                type="button"
                class="remove"
                data-testid="relations-parent-remove"
                data-id={parent.id}
                disabled={busy}
                aria-label={`remove parent ${parent.id}`}
                title="remove the parent link"
                onclick={() => void removeLink("parent", parent!.id)}
              >
                ×
              </button>
            </span>
          {/if}
        </li>
      </ul>
    </section>
  {/if}

  {#if children.length > 0}
    <!-- TCK-0116: the Children group — status dots, `n/m done`, the
         TCK-0081 fold after five, `+ New child`, and the board filter. -->
    <section class="group" data-testid="relations-children">
      <h4 class="tk-field-label children-head">
        <span>
          Children<span class="count" data-testid="relations-children-count">{childrenDone}/{children.length} done</span>
        </span>
        <span class="head-actions">
          {#if code}
            <a
              class="tk-btn tk-btn-ghost tk-btn-sm"
              data-testid="relations-show-children"
              href={childrenHref(code)}
              onclick={(event) => {
                if (!isPlainClick(event)) return;
                event.preventDefault();
                router.go(childrenHref(code));
              }}
            >Show children</a>
          {/if}
          {#if onNewChild && !readonly}
            <button
              type="button"
              class="tk-btn tk-btn-ghost tk-btn-sm"
              data-testid="relations-new-child"
              onclick={() => onNewChild?.()}
            >+ New child</button>
          {/if}
        </span>
      </h4>
      <ul>
        {#each shownChildren as child (child.id)}
          <li>
            <a
              class="chip"
              class:satisfied={isClosedStatus(child.status)}
              href={ticketHref(child.id)}
              draggable="false"
              data-testid="relations-child-chip"
              data-id={child.id}
              data-status={child.status}
              title={`${child.id} · ${child.title} — ${child.status}`}
              onclick={follow}
            >
              <span class="dot" style={`--st:${statusColor(child.status)}`} aria-hidden="true"></span>
              <span class="chip-text">{child.id} · {child.title}</span>
            </a>
            {#if !readonly}
              <button
                type="button"
                class="remove"
                data-testid="relations-child-remove"
                data-id={child.id}
                disabled={busy}
                aria-label={`unlink child ${child.id}`}
                title="make it no longer a child of this ticket"
                onclick={() => void removeLink("parent", id, child.id)}
              >
                ×
              </button>
            {/if}
          </li>
        {/each}
      </ul>
      {#if children.length > CAP}
        <button
          type="button"
          class="tk-btn tk-btn-ghost tk-btn-sm more"
          data-testid="relations-toggle"
          onclick={() => toggleList("children")}
        >
          {expandedLists.children ? "Show less" : `Show all ${children.length}`}
        </button>
      {/if}
    </section>
  {/if}

  {#if linkCount === 0}
    <!-- TCK-0083: a bare `none` line per list is zero-information noise
         (the TCK-0052 zero-chip precedent) — empty groups stay home, and
         an all-empty panel invites instead. -->
    <p class="empty" data-testid="relations-empty">
      {readonly ? "No links" : "No links yet — + Add to link this ticket as blocks, blocked-by, or related"}
    </p>
  {/if}

  {#each LISTS as list (list.key)}
    <!-- A group renders only when it has something to say — chips, or
         (blocked-by only) the transitive chain line. -->
    {#if links[list.key].length > 0 || (list.key === "blocked_by" && transitive)}
      <section class="group" data-testid="relations-{list.key}">
        <h4 class="tk-field-label">
          {list.label}{#if links[list.key].length > 0}<span class="count">{links[list.key].length}</span>{/if}
        </h4>
        <ul>
          {#each (expandedLists[list.key] ? links[list.key] : links[list.key].slice(0, CAP)) as entry (entry)}
            <li>
              <!-- TCK-0081: the chip IS the navigation — one click opens
                   the target ticket; the full `id · title` rides the
                   tooltip. Inert when the host passes no project code
                   (unit mounts). -->
              <a
                class="chip"
                class:satisfied={satisfied(list.key, entry)}
                href={ticketHref(entry)}
                draggable="false"
                data-testid="relations-chip"
                data-id={entry}
                data-satisfied={satisfied(list.key, entry) ? "" : undefined}
                title={(known[entry]?.title ? `${entry} · ${known[entry].title}` : entry) +
                  (satisfied(list.key, entry) ? ` — ${known[entry]?.deleted_at ? "deleted" : known[entry]?.status}, no longer blocking` : "")}
                onclick={follow}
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
              </a>
              {#if !readonly}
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
              {/if}
            </li>
          {/each}
        </ul>
        {#if links[list.key].length > CAP}
          <button
            type="button"
            class="tk-btn tk-btn-ghost tk-btn-sm more"
            data-testid="relations-toggle"
            onclick={() => toggleList(list.key)}
          >
            {expandedLists[list.key] ? "Show less" : `Show all ${links[list.key].length}`}
          </button>
        {/if}
        {#if list.key === "blocked_by" && transitive}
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

  {#if pickerOpen && !readonly}
    <div class="picker" data-testid="relations-picker">
      <label class="tk-field-label">
        Kind
        <select data-testid="relations-picker-kind" bind:value={pickerKind}>
          <option value="blocks">Blocks</option>
          <option value="blocked-by">Blocked by</option>
          <option value="related">Related</option>
          <option value="parent">Parent of this ticket</option>
        </select>
      </label>
      <label class="tk-field-label">
        Find
        <input
          data-testid="relations-picker-search"
          type="search"
          placeholder="ID or title (↑↓ · Enter)"
          value={query}
          oninput={(event) => onQueryInput(event.currentTarget.value)}
          onkeydown={onSearchKeydown}
        />
      </label>
      <ul class="results" data-testid="relations-picker-results">
        {#if searching && results.length === 0 && query.trim().length > 0}
          <li class="none">Searching…</li>
        {:else if entries.length === 0}
          <li class="none">{suggestionsLoading ? "Loading suggestions…" : "No candidates"}</li>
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
  /* TCK-0101: heading type is .tk-section-label (the panel) over
     .tk-field-label (each kind group); the + Add is a small secondary. */
  h3 {
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
    justify-content: space-between;
  }
  h4 {
    margin: 0;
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
  /* The chip is a link (TCK-hr1p) with a button's manners: no underline,
     no text selection, the touch floor — flex so the status dot and the
     ellipsized text share the row. */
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
    line-height: normal;
    max-width: 100%;
    min-width: 0;
    overflow: hidden;
    padding: 2px var(--tk-space-2);
    text-decoration: none;
    user-select: none;
  }
  @media (pointer: coarse) {
    .chip {
      min-height: 2.25rem;
    }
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
  /* The `Show all N` / `Show less` fold (TCK-0081) is a small ghost
     button now (TCK-0101) — no local skin. */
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
  /* TCK-p3gf: can it start, and what holds it back: one wrapping line. */
  .readiness {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1) var(--tk-space-2);
    margin: 0;
  }
  .readiness .blocked {
    color: var(--tk-danger);
  }
  .readiness .waiting:not(.agent) {
    color: var(--tk-status-doing-ink);
    font-weight: 600;
  }
  .readiness .by {
    align-items: center;
    display: inline-flex;
    gap: var(--tk-space-1);
  }
  .readiness .chip {
    font-family: var(--tk-font-mono);
    white-space: nowrap;
  }
  .readiness .via {
    white-space: nowrap;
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
    color: var(--tk-status-doing-ink);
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
  /* TCK-0116: the Children heading carries its actions at the right. */
  .children-head {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1);
    justify-content: space-between;
  }
  .head-actions,
  .row-actions {
    align-items: center;
    display: inline-flex;
    flex: 0 0 auto;
    gap: var(--tk-space-1);
  }
  /* TCK-0116: the mismatch banner — the amber advisory skin (it warns,
     never blocks), one line that wraps on phones. */
  .mismatch {
    align-items: center;
    background: color-mix(in srgb, var(--tk-status-doing) 10%, transparent);
    border: 1px solid color-mix(in srgb, var(--tk-status-doing) 55%, transparent);
    border-radius: var(--tk-radius);
    color: var(--tk-status-doing-ink);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    justify-content: space-between;
    margin: 0;
    padding: var(--tk-space-1) var(--tk-space-2);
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
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
  }
  .picker select,
  .picker input {
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  .picker select {
    padding-right: var(--tk-select-pad-end);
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
