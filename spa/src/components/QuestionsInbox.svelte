<script lang="ts">
  // The questions inbox — the human's answering surface (TCK-0027), for
  // one project (/:code/q) or every project (/q, TCK-st5d). TCK-t8a2 (v3,
  // TCK-3q0b's mockup sections 1, 6 and 7): a triage list beside ONE
  // decision panel (TCK-paa6).
  //
  // - The list is grouped by ticket in triage order (lib/questionWalk.ts:
  //   blocking first, then oldest; a ticket holding a blocking question
  //   leads). Each row is one button: the question's display title (two
  //   lines), its age, `● blocking`, and `→ <recommended>` or `no
  //   recommendation`. `j`/`k` and a click move the panel; nothing expands.
  // - Two tabs: To decide (open, not flagged) and Waiting on agent
  //   (answered, or flagged), with the `N on a closed ticket` chip and
  //   `Close question…` (an inline confirm, then a resolve).
  // - After a decision: undo is offered, the row stays in place struck
  //   through, and after ADVANCE_MS the panel moves to the next question
  //   to decide (a pointer or key move in between cancels the move). When
  //   none is left, "Nothing to decide". `u` undoes and reselects.
  // - URL state rides replaceState only: `?q=` (the selection, unless it
  //   is the tab's first row), `?tab=waiting`, `?closed=1`.
  // - TCK-st5d: the route hands in the rows, each with its `project`, and
  //   the scope (`code`, null = every project). Everything here is keyed by
  //   project + qid (lib/questionKey.ts) and every write, link and asset
  //   goes to the ROW's project. Every project: `?project=` filters (one
  //   chip per project), `?q=` is `<CODE>.<qid>`, a project that could not
  //   be read is one line above the list, and a ticket opens on its own
  //   page (the drawer needs a project feed).
  // - Layout: side by side from 900px, stacked (list above the panel)
  //   below, and the list alone at phone width (≤ 48rem), where a tap opens
  //   the question page.
  // - SSE refetches never move the selection; only a decision advances.
  // - TCK-srfk: "Open ticket", the ticket-line id, a linkified id and `o`
  //   open the ticket in the peek drawer (`?peek=`, lib/peek.svelte.ts)
  //   over the panel's right side, nothing dimmed, "opened from <qid>".
  //   Esc order: a panel box, then the drawer (focus back to its opener),
  //   then the inbox's own. Keys typed inside the drawer stay the drawer's.
  import { tick, untrack } from "svelte";
  import {
    questionAnswer,
    questionApprove,
    questionClarify,
    questionResolve,
    questionUnanswer,
    questionUnapprove,
    questionUnclarify,
  } from "../api/questions.ts";
  import AnswerText from "./AnswerText.svelte";
  import DecisionPanel from "./DecisionPanel.svelte";
  import NothingToDecide from "./NothingToDecide.svelte";
  import AssetViewerHost from "./AssetViewerHost.svelte";
  import QuestionOutcome from "./QuestionOutcome.svelte";
  import UndoToast from "./UndoToast.svelte";
  import MarkdownView from "./MarkdownView.svelte";
  import PeekDrawer from "./PeekDrawer.svelte";
  import { createPeek, inDrawer, openerFor } from "../lib/peek.svelte.ts";
  import type { ProjectFeed } from "../events/feed.svelte.ts";
  import type { DecisionActions, DecisionRecord } from "../lib/decisionModel.ts";
  import { undo, type UndoOffer } from "../lib/undo.svelte.ts";
  import {
    ADVANCE_MS,
    advanceTarget,
    onClosedTicket,
    toDecide,
    triageGroups,
    triageOrder,
    waitingOnAgent,
  } from "../lib/questionWalk.ts";
  import { displayQuestion } from "../lib/questionLegacy.ts";
  import { statusColor } from "../lib/statusColor.ts";
  import { invalidate } from "../state/queries.svelte.ts";
  import { ConflictError } from "../api/envelope.ts";
  import { absoluteStamp, ageOf, questionMarkdown, questionPageLink } from "../lib/questions.ts";
  import { findQuestion, keyOf, questionKey } from "../lib/questionKey.ts";
  import { inboxKey } from "../lib/inboxKeys.ts";
  import { help } from "../lib/help.svelte.ts";
  import { palette } from "../lib/palette.svelte.ts";
  import { layout } from "../lib/layout.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import type { TicketRefs } from "../lib/ticketRefs.svelte.ts";
  import { assetIndex, assetUrlMap, mentionsAssets, useTicketAssets } from "../lib/assetUrls.ts";
  import { projectKey, type QueryEntry } from "../state/queries.svelte.ts";
  import type { AssetRow, GlobalInboxRow, InboxProject } from "../api/types.ts";

  let {
    code,
    data,
    error = null,
    projects = [],
    feed,
  }: {
    /** The scope: one project, or null for every project. */
    code: string | null;
    /** Open + answered questions, oldest first; undefined while loading. */
    data: GlobalInboxRow[] | undefined;
    /** Why there is no `data`. */
    error?: Error | null;
    /** Every project's scope: the projects behind the rows. */
    projects?: InboxProject[];
    /** The project's feed (the ticket drawer's); absent = no drawer. */
    feed?: ProjectFeed;
  } = $props();

  const scope = untrack(() => code);
  const basePath = scope === null ? "/q" : `/${scope}/q`;

  const rows = $derived(data ?? []);
  const loaded = $derived(data !== undefined);
  const byKey = (key: string | null) => (key === null ? undefined : rows.find((row) => keyOf(row) === key));

  // TCK-hg07: `assets/<name>` references resolve here too. The inbox has
  // no per-row asset list, so a ticket's list is fetched only when one of
  // its rows' markdown mentions `assets/` (a plain inbox makes no extra
  // request). One query per ticket, shared by its rows; a ticket id names
  // its ticket only with the project (TCK-st5d).
  const ticketKey = (row: { project: string; ticket: string }): string => projectKey(row.project, row.ticket);
  let assetQueries = $state<Record<string, QueryEntry<{ assets: AssetRow[] }>>>({});
  $effect(() => {
    const wanted = new Map(
      rows
        .filter((row) => mentionsAssets(...questionMarkdown(row)))
        .map((row) => [ticketKey(row), row]),
    );
    const next: Record<string, QueryEntry<{ assets: AssetRow[] }>> = {};
    for (const [key, row] of wanted) next[key] = untrack(() => useTicketAssets(row.ticket, row.project));
    for (const query of Object.values(next)) query.mounted = true;
    assetQueries = next;
    return () => {
      for (const query of Object.values(next)) query.mounted = false;
    };
  });
  const assetMaps = $derived(
    new Map(
      rows
        .filter((row) => assetQueries[ticketKey(row)] !== undefined)
        .map((row) => {
          const list = assetQueries[ticketKey(row)]!.data?.assets;
          return [ticketKey(row), { urls: assetUrlMap(row.ticket, row.project, list), rows: assetIndex(list) }];
        }),
    ),
  );
  /** The embed the viewer is open at (TCK-xfx1), by its question's ticket. */
  let viewing = $state<{ project: string; ticket: string; aid: string } | null>(null);

  /** What a row's markdown needs to show its ticket's assets. */
  function embeds(row: GlobalInboxRow) {
    const maps = assetMaps.get(ticketKey(row));
    const { project, ticket } = row;
    return {
      assetUrls: maps?.urls,
      assets: maps?.rows,
      onOpenAsset: (aid: string) => (viewing = { project, ticket, aid }),
    };
  }

  // --- layout ---------------------------------------------------------------------------

  const phone = $derived(layout.phone);
  const stacked = $derived(layout.under(900));

  // --- tabs, the chip, the struck rows --------------------------------------------------

  type Tab = "decide" | "waiting";
  const initial = new URLSearchParams(location.search);
  let tab = $state<Tab>(initial.get("tab") === "waiting" ? "waiting" : "decide");
  let closedOnly = $state(initial.get("closed") === "1");
  const requested = initial.get("q");

  // --- the project filter (TCK-st5d) -----------------------------------------------------

  /** The project asked for; `filter` is it once it names one to show. */
  let filterRequest = $state<string | null>(scope === null ? initial.get("project") : null);
  const knownRequest = $derived(
    filterRequest !== null && projects.some((project) => project.shortcode === filterRequest) ? filterRequest : null,
  );
  const unreadable = $derived(projects.filter((project) => project.error !== null));
  const filter = $derived(
    knownRequest !== null &&
      (!unreadable.some((project) => project.shortcode === knownRequest) ||
        rows.some((row) => row.project === knownRequest))
      ? knownRequest
      : null,
  );
  const scoped = $derived(filter === null ? rows : rows.filter((row) => row.project === filter));
  const inTab = $derived(tab === "decide" ? toDecide : waitingOnAgent);
  /** One chip per project with questions (and the one filtered to). */
  const chips = $derived(
    projects
      .map(({ shortcode }) => ({ shortcode, rows: rows.filter((row) => row.project === shortcode) }))
      .filter((chip) => chip.rows.length > 0 || chip.shortcode === filter)
      .map((chip) => ({ shortcode: chip.shortcode, count: chip.rows.filter(inTab).length })),
  );

  function setFilter(next: string | null): void {
    if (filter === next) return;
    cancelAdvance();
    filterRequest = next;
    confirming = null;
    const list = triageOrder(tabRows(tab, kept, filterClosed));
    if (!list.some((row) => keyOf(row) === selectedKey)) selectedKey = list[0] ? keyOf(list[0]) : null;
  }

  // --- the tab's rows ----------------------------------------------------------------------

  /** Rows kept in place this session (decided, or restored by an undo)
   * — cleared on a tab switch; `struck` is the decided subset. */
  let kept = $state<ReadonlySet<string>>(new Set());
  let struck = $state<ReadonlySet<string>>(new Set());

  const decideRows = $derived(scoped.filter(toDecide));
  const waitingRows = $derived(scoped.filter(waitingOnAgent));
  const closedCount = $derived(waitingRows.filter(onClosedTicket).length);
  const filterClosed = $derived(tab === "waiting" && closedOnly && closedCount > 0);
  /** To decide, not yet decided here: the empty state's count. */
  const pending = $derived(decideRows.filter((row) => !struck.has(keyOf(row))).length);

  function tabRows(which: Tab, keep: ReadonlySet<string>, closed: boolean): GlobalInboxRow[] {
    return which === "decide"
      ? scoped.filter((row) => toDecide(row) || keep.has(keyOf(row)))
      : waitingRows.filter((row) => !closed || onClosedTicket(row));
  }

  const groups = $derived(triageGroups(tabRows(tab, kept, filterClosed)));
  const visible = $derived(groups.flatMap((group) => group.rows));

  // --- the selection ------------------------------------------------------------------------

  let selectedKey = $state<string | null>(null);
  let seeded = false;

  $effect(() => {
    if (!loaded) return;
    const first = visible[0] ? keyOf(visible[0]) : null;
    untrack(() => {
      if (!seeded) {
        seeded = true;
        // `?q=` (a legacy id resolves through `was`) picks the tab it lives in.
        const hit = findQuestion(requested, rows);
        if (hit !== undefined) {
          if (toDecide(hit)) tab = "decide";
          else if (waitingOnAgent(hit)) tab = "waiting";
          if (filter !== null && filter !== hit.project) filterRequest = null;
          selectedKey = keyOf(hit);
        } else {
          selectedKey = first;
        }
        return;
      }
      // Live updates never move the selection — unless it left the
      // open + answered list entirely (resolved, deleted).
      if (byKey(selectedKey) === undefined) selectedKey = first;
    });
  });

  const selected = $derived(byKey(selectedKey));

  // URL state: replaceState only, so Back is never polluted.
  $effect(() => {
    const params = new URLSearchParams();
    if (knownRequest !== null) params.set("project", knownRequest);
    if (tab === "waiting") params.set("tab", "waiting");
    if (tab === "waiting" && closedOnly) params.set("closed", "1");
    if (selected !== undefined && selected !== visible[0]) params.set("q", scope === null ? keyOf(selected) : selected.id);
    if (peek !== null && peek.id !== null) params.set("peek", peek.id);
    if (!loaded || location.pathname !== basePath) return;
    const search = params.toString();
    const url = `${location.pathname}${search ? `?${search}` : ""}`;
    if (url !== `${location.pathname}${location.search}`) history.replaceState(history.state, "", url);
  });

  // --- moving -------------------------------------------------------------------------------

  let advanceTimer: ReturnType<typeof setTimeout> | null = null;
  let advancing = $state(false);

  function cancelAdvance(): void {
    if (advanceTimer !== null) clearTimeout(advanceTimer);
    advanceTimer = null;
    advancing = false;
  }

  $effect(() => cancelAdvance);

  let panelEl: HTMLElement | undefined = $state();

  function select(key: string, how: "pointer" | "key" | "advance" | "undo"): void {
    if (how === "pointer" || how === "key") cancelAdvance();
    selectedKey = key;
    if (how === "pointer") {
      if (stacked) void tick().then(() => panelEl?.scrollIntoView?.({ block: "start" }));
      return;
    }
    void tick().then(() => {
      const row = byKey(key);
      const el =
        row &&
        document.querySelector(
          `[data-testid="inbox-row"][data-project="${CSS.escape(row.project)}"][data-qid="${CSS.escape(row.id)}"]`,
        );
      if (el && typeof el.scrollIntoView === "function") el.scrollIntoView({ block: "nearest" });
      if (how === "key" && stacked) panelEl?.scrollIntoView?.({ block: "nearest" });
    });
  }

  function onRowClick(event: MouseEvent, row: GlobalInboxRow): void {
    // Phone: the list stands alone; the question page is the panel.
    if (phone) {
      if (!isPlainClick(event)) return;
      event.preventDefault();
      router.go(questionPageLink(row.project, row.id));
      return;
    }
    select(keyOf(row), "pointer");
  }

  function setTab(next: Tab): void {
    if (tab === next) return;
    cancelAdvance();
    tab = next;
    kept = new Set();
    struck = new Set();
    confirming = null;
    const first = triageOrder(tabRows(next, kept, next === "waiting" && closedOnly && closedCount > 0))[0];
    selectedKey = first ? keyOf(first) : null;
  }

  function toggleClosed(): void {
    cancelAdvance();
    closedOnly = !closedOnly;
    confirming = null;
    const list = triageOrder(tabRows("waiting", kept, closedOnly && closedCount > 0));
    if (!list.some((row) => keyOf(row) === selectedKey)) selectedKey = list[0] ? keyOf(list[0]) : null;
  }

  // --- the ticket drawer (TCK-srfk) ------------------------------------------------------

  const peek = untrack(() => feed) ? createPeek({ restoreFocus: true }) : null;
  /** The question the drawer was opened from (a cold `?peek=` load: the
   * selected one). */
  let peekFrom = $state<string | null>(null);

  function ticketPath(project: string, ticket: string): string {
    return `/${project}/t/${encodeURIComponent(ticket)}`;
  }

  function openTicket(project: string, ticket: string, from: string): void {
    if (peek === null) {
      router.go(ticketPath(project, ticket));
      return;
    }
    if (peek.id === null) peekFrom = from;
    peek.show(ticket, openerFor());
  }

  /** TCK-ag4w: the ticket references of a row's texts. */
  function rowRefs(row: GlobalInboxRow): TicketRefs {
    return {
      code: row.project,
      self: row.ticket,
      onopen: (id) => openTicket(row.project, id, row.id),
      readonly: row.ticket_deleted,
    };
  }

  function groupLink(event: MouseEvent, path: string): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(path);
  }

  // --- keys -----------------------------------------------------------------------------------

  function typingInto(event: KeyboardEvent): boolean {
    const el = event.target as Element | null;
    return !!el?.closest?.("input, textarea, select, [contenteditable]");
  }

  function onInboxKeydown(event: KeyboardEvent): void {
    // The panel handled it (a choice, Decide, a box's Esc).
    if (event.defaultPrevented) return;
    if (help.open || palette.open || viewing !== null) return; // a modal owns the keyboard
    if (peek?.onEscape(event) || inDrawer(event)) return; // the drawer's keys
    if (typingInto(event) || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === "u") {
      if (undo.current === null) return;
      event.preventDefault();
      void runUndo();
      return;
    }
    const action = inboxKey(
      event.key,
      visible.map(keyOf),
      selectedKey,
    );
    switch (action.kind) {
      case "none":
        return;
      case "select":
        select(action.id, "key");
        break;
      case "open": {
        const row = byKey(action.id);
        if (!row) return;
        openTicket(row.project, row.ticket, row.id);
        break;
      }
    }
    event.preventDefault();
  }

  // --- the writes -----------------------------------------------------------------------------

  function refresh(): void {
    invalidate("/api/questions");
  }

  /** One decision-panel write: a ConflictError committed (drift left)
   * and counts as landed; any other error rejects to the panel, which
   * shows it under its decide row. */
  async function write<T>(send: () => Promise<T>): Promise<T | undefined> {
    try {
      return await send();
    } catch (cause) {
      if (!(cause instanceof ConflictError)) throw cause;
      return undefined;
    } finally {
      refresh();
    }
  }

  function rowActions({ project, ticket, id }: GlobalInboxRow): DecisionActions {
    return {
      approve: (n) => write(() => questionApprove(project, ticket, id, n)),
      unapprove: (n) => write(() => questionUnapprove(project, ticket, id, n)),
      answer: (text) => write(() => questionAnswer(project, ticket, id, text)),
      unanswer: () => write(() => questionUnanswer(project, ticket, id)),
      clarify: (note) => write(() => questionClarify(project, ticket, id, note)),
      unclarify: () => write(() => questionUnclarify(project, ticket, id)),
    };
  }

  /** A decision landed: offer undo, strike the row, and move on after
   * ADVANCE_MS (on To decide; a Change on Waiting stays put). */
  function ondecided(record: DecisionRecord): void {
    undo.offer(record);
    refresh();
    if (tab !== "decide") return;
    const decided = questionKey(record.project, record.qid);
    const snapshot = visible.map(keyOf);
    kept = new Set(kept).add(decided);
    struck = new Set(struck).add(decided);
    cancelAdvance();
    if (selectedKey !== decided) return; // moved on while it was written
    advancing = true;
    advanceTimer = setTimeout(() => {
      advanceTimer = null;
      advancing = false;
      const live = decideRows.map(keyOf).filter((key) => !struck.has(key));
      const next = advanceTarget(snapshot, decided, live);
      if (next !== null) select(next, "advance");
    }, ADVANCE_MS);
  }

  async function runUndo(): Promise<void> {
    const offer = await undo.run();
    if (offer !== null) restored(offer);
  }

  /** An undo landed: the question is back in To decide — show it there. */
  function restored({ project, qid }: UndoOffer): void {
    if (scope !== null && project !== scope) return; // decided in another project
    cancelAdvance();
    const key = questionKey(project, qid);
    if (filter !== null && filter !== project) filterRequest = null;
    if (tab !== "decide") {
      tab = "decide";
      kept = new Set();
      struck = new Set();
      confirming = null;
    }
    const nextStruck = new Set(struck);
    nextStruck.delete(key);
    struck = nextStruck;
    kept = new Set(kept).add(key); // in place until the refetch shows it open
    select(key, "undo");
  }

  // --- Close question (a resolve) ---------------------------------------------------------

  let confirming = $state<string | null>(null);
  let closing = $state<string | null>(null);
  let errors = $state<Record<string, string>>({});

  async function closeQuestion(row: GlobalInboxRow): Promise<void> {
    if (closing !== null) return;
    const key = keyOf(row);
    closing = key;
    errors = { ...errors, [key]: "" };
    try {
      await questionResolve(row.project, row.ticket, row.id);
      confirming = null;
    } catch (cause) {
      if (cause instanceof ConflictError) confirming = null; // committed, drift left
      else errors = { ...errors, [key]: (cause as Error).message };
    } finally {
      closing = null;
      refresh();
    }
  }

  // --- row text ---------------------------------------------------------------------------------

  function recommended(row: GlobalInboxRow): { title: string | null; context: boolean } {
    const display = displayQuestion(row);
    return { title: display.options.find((option) => option.recommended)?.title ?? null, context: display.context !== null };
  }

  const position = $derived.by(() => {
    const keys = visible.map(keyOf);
    const at = selectedKey === null ? -1 : keys.indexOf(selectedKey);
    return {
      pos: at === -1 ? null : `${at + 1} of ${keys.length}`,
      prev: at > 0 ? keys[at - 1]! : null,
      next: at === -1 ? (keys[0] ?? null) : (keys[at + 1] ?? null),
    };
  });
  const nav = $derived({
    pos: position.pos,
    prev: position.prev !== null ? () => select(position.prev!, "key") : undefined,
    next: position.next !== null ? () => select(position.next!, "key") : undefined,
  });

  const showNothing = $derived(loaded && tab === "decide" && pending === 0 && !advancing);
  /** Every project: to decide outside the filter (the way out of an empty one). */
  const elsewhere = $derived(filter === null ? 0 : rows.filter((row) => toDecide(row) && row.project !== filter).length);
  const nowhere = $derived(
    scope !== null
      ? `in ${scope}`
      : filter !== null
        ? `in ${filter}`
        : unreadable.length > 0
          ? "in the projects that could be read"
          : "anywhere",
  );
</script>

<svelte:window onkeydown={onInboxKeydown} onpopstate={() => peek?.onPopState()} />

<section
  class="inbox"
  class:docked={peek !== null && peek.id !== null && layout.docks}
  class:stacked
  data-testid="questions-inbox"
  data-scope={scope ?? "all"}
>
  {#each unreadable as project (project.shortcode)}
    <details class="unreadable" data-testid="inbox-project-error" data-project={project.shortcode}>
      <summary><b>{project.shortcode}</b> could not be read</summary>
      <p>{project.error?.message}</p>
    </details>
  {/each}
  <div class="split" class:solo={showNothing || !loaded || rows.length === 0} data-testid="inbox-split">
    <nav class="list" aria-label="Questions">
      <div class="list-head">
        <h1 class="title">{scope === null ? "All questions" : "Questions"}</h1>
        <div class="tabs" role="tablist" aria-label="question state" data-testid="inbox-views">
          <button
            type="button"
            role="tab"
            aria-selected={tab === "decide"}
            data-testid="inbox-tab-decide"
            onclick={() => setTab("decide")}
          >
            To decide <span data-testid="inbox-count">{decideRows.length}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "waiting"}
            data-testid="inbox-tab-waiting"
            onclick={() => setTab("waiting")}
          >
            Waiting on agent <span data-testid="inbox-count">{waitingRows.length}</span>
          </button>
        </div>
        {#if chips.length > 1 || filter !== null}
          <div class="tabs chips" role="group" aria-label="Project" data-testid="inbox-projects">
            <button
              type="button"
              aria-pressed={filter === null}
              data-testid="inbox-project-chip"
              data-project="all"
              onclick={() => setFilter(null)}
            >
              All <span>{rows.filter(inTab).length}</span>
            </button>
            {#each chips as chip (chip.shortcode)}
              <button
                type="button"
                aria-pressed={filter === chip.shortcode}
                data-testid="inbox-project-chip"
                data-project={chip.shortcode}
                onclick={() => setFilter(chip.shortcode)}
              >
                {chip.shortcode} <span>{chip.count}</span>
              </button>
            {/each}
          </div>
        {/if}
        {#if tab === "waiting" && closedCount > 0}
          <button
            type="button"
            class="filterchip"
            aria-pressed={closedOnly}
            data-testid="inbox-closed-chip"
            onclick={toggleClosed}>{closedCount} on a closed ticket</button
          >
        {/if}
      </div>

      {#if error && !loaded}
        <p class="error pad" data-testid="inbox-error">{error.message}</p>
      {:else if !loaded}
        <div class="skelwrap pad" data-testid="inbox-loading" role="status">
          <p class="sr">Loading…</p>
          {#each [0, 1, 2] as ghost (ghost)}
            <div class="tk-skel-card">
              <span class="tk-skel-line" style="width:30%"></span>
              <span class="tk-skel-line" style="width:70%"></span>
            </div>
          {/each}
        </div>
      {:else if scope === null && projects.length === 0}
        <p class="none pad" data-testid="inbox-no-projects">
          No projects yet — run <code>ticket init &lt;CODE&gt;</code> in one, and its questions land here.
        </p>
      {:else if rows.length === 0 && projects.length > 0 && unreadable.length === projects.length}
        <p class="none pad" data-testid="inbox-none-readable">No project could be read.</p>
      {:else if showNothing}
        <NothingToDecide where={nowhere} waiting={waitingRows.length} onshowwaiting={() => setTab("waiting")}>
          {#if elsewhere > 0}
            <button
              type="button"
              class="tk-btn tk-btn-secondary"
              data-testid="nothing-show-all"
              onclick={() => setFilter(null)}>Show all projects ({elsewhere} to decide)</button
            >
          {/if}
          {#if rows.length === 0}
            <!-- The spec's empty state, VERBATIM — it teaches the loop. -->
            <p class="loop" data-testid="inbox-empty">
              No open questions. When your coding agent needs a decision, it runs
              <code>ticket task &lt;ID&gt; question add</code> — questions land here, you approve a
              suggestion or write an answer, and the agent picks it up with
              <code>ticket task &lt;ID&gt; question list --status answered</code>.
            </p>
          {/if}
        </NothingToDecide>
      {:else if visible.length === 0}
        <p class="none pad" data-testid="inbox-waiting-empty">Nothing is waiting on the agent.</p>
      {:else}
        <ul data-testid="inbox-list">
          {#each groups as group (group.ticket)}
            {@const head = group.rows[0]!}
            <li class="group" data-testid="inbox-group" data-ticket={group.ticket}>
              {#if scope === null}<span class="proj" data-testid="inbox-group-project">{head.project} ·</span>{/if}
              <a
                class="tid"
                href={ticketPath(head.project, group.ticket)}
                aria-label={`Open ticket ${group.ticket}: ${head.ticket_title}`}
                data-testid="inbox-group-link"
                onclick={(event) => groupLink(event, ticketPath(head.project, group.ticket))}>{group.ticket}</a
              >
              <span class="t">{head.ticket_title}</span>
              {#if onClosedTicket(head)}
                <span class="tstatus" data-testid="inbox-group-status"
                  ><span class="dot" style:background={statusColor(head.ticket_status ?? "")}></span>{head.ticket_status}</span
                >
              {/if}
              {#if head.ticket_deleted}
                <span class="deleted-chip" data-testid="inbox-deleted-chip">deleted</span>
              {/if}
            </li>
            {#each group.rows as row (keyOf(row))}
              {@const key = keyOf(row)}
              {@const rec = recommended(row)}
              {@const current = key === selectedKey}
              {@const done = struck.has(key)}
              {@const closed = tab === "waiting" && onClosedTicket(row)}
              <li class="item" class:warnrow={closed} data-testid="inbox-item" data-project={row.project} data-qid={row.id}>
                <button
                  type="button"
                  class="row"
                  class:done
                  aria-current={current ? "true" : undefined}
                  data-testid="inbox-row"
                  data-project={row.project}
                  data-qid={row.id}
                  data-status={row.status}
                  data-done={done ? "true" : undefined}
                  onclick={(event) => onRowClick(event, row)}
                >
                  <span class="q" data-testid="inbox-row-question"
                    ><MarkdownView source={displayQuestion(row).title} inline {...embeds(row)} /></span
                  >
                  {#if tab === "decide"}
                    <span class="meta">
                      <span data-testid="inbox-age" title={absoluteStamp(row.date)}>{ageOf(row.date)}</span>
                      {#if row.blocking}<span class="blk" data-testid="inbox-blocking">● blocking</span>{/if}
                      <span class="rec" data-testid="inbox-rec"
                        >{#if rec.title !== null}→ <MarkdownView source={rec.title} inline {...embeds(row)} />{:else}no recommendation{rec.context
                            ? ""
                            : " · no context"}{/if}</span
                      >
                    </span>
                  {:else if row.status === "open" && row.clarify}
                    <!-- Waiting on agent: a clarify request; an answered row's
                         dates ride its outcome below. -->
                    <span class="meta">
                      <span data-testid="inbox-clarify-meta" title={absoluteStamp(row.clarify.date)}
                        >asked for more context · {ageOf(row.clarify.date)}</span
                      >
                      {#if row.blocking}<span class="blk" data-testid="inbox-blocking">● blocking</span>{/if}
                    </span>
                  {:else if row.blocking}
                    <span class="meta"><span class="blk" data-testid="inbox-blocking">● blocking</span></span>
                  {/if}
                </button>
                {#if tab === "waiting"}
                  <div class="extra">
                    {#if row.status === "answered"}
                      <QuestionOutcome view={row} {...embeds(row)} refs={rowRefs(row)} compact waiting />
                    {:else if row.clarify?.note}
                      <div class="clar" data-testid="inbox-clarify-note">
                        <AnswerText source={row.clarify.note} inline {...embeds(row)} refs={rowRefs(row)} />
                      </div>
                    {/if}
                    {#if row.status === "answered" && !row.ticket_deleted}
                      <p class="closeline">
                        {#if closed}
                          <span class="pill-warn" data-testid="inbox-closed-warning"
                            >The ticket is {row.ticket_status} but the question was never resolved.</span
                          >
                        {/if}
                        <button
                          type="button"
                          class="tk-btn tk-btn-ghost linkbtn"
                          data-testid="inbox-close-open"
                          aria-expanded={confirming === key}
                          onclick={() => (confirming = confirming === key ? null : key)}>Close question…</button
                        >
                      </p>
                      {#if confirming === key}
                        <div class="confirm" data-testid="inbox-close-confirm" role="group" aria-label={`Close ${row.id}`}>
                          Close {row.id} without the agent resolving it? Your answer stays on the ticket, but no agent will be
                          asked to act on it.
                          <span class="cbtns">
                            <button
                              type="button"
                              class="tk-btn tk-btn-secondary tk-btn-sm"
                              data-testid="inbox-close-confirm-yes"
                              disabled={closing !== null}
                              onclick={() => void closeQuestion(row)}>Close question</button
                            >
                            <button
                              type="button"
                              class="tk-btn tk-btn-secondary tk-btn-sm"
                              data-testid="inbox-close-cancel"
                              onclick={() => (confirming = null)}>Cancel</button
                            >
                          </span>
                        </div>
                      {/if}
                    {/if}
                    {#if errors[key]}
                      <p class="error rowerror" data-testid="inbox-row-error">{errors[key]}</p>
                    {/if}
                  </div>
                {/if}
              </li>
            {/each}
          {/each}
        </ul>
      {/if}

      {#if !showNothing}
      <div class="list-foot keys" data-testid="inbox-keys">
        <span><kbd>j</kbd><kbd>k</kbd> move</span>
        <span><kbd>1</kbd>–<kbd>9</kbd> choose</span>
        <span><kbd>↵</kbd> decide</span>
        <span><kbd>a</kbd> answer / note</span>
        <span><kbd>c</kbd> ask for context</span>
        <span><kbd>o</kbd> open ticket</span>
        <span><kbd>u</kbd> undo</span>
      </div>
      {/if}
    </nav>

    {#if loaded && !showNothing && rows.length > 0 && !phone}
      <div class="panel" bind:this={panelEl} data-testid="inbox-panel">
        {#if selected}
          <DecisionPanel
            view={selected}
            code={selected.project}
            {...embeds(selected)}
            actions={selected.ticket_deleted ? undefined : rowActions(selected)}
            {nav}
            onopenticket={(ticket, from) => openTicket(selected.project, ticket, from)}
            {ondecided}
            keys
            layout="panel"
            disabled={closing === selectedKey}
          />
        {:else}
          <p class="none" data-testid="inbox-panel-empty">Select a question.</p>
        {/if}
      </div>
    {/if}
  </div>
  {#if scope !== null && feed && peek !== null && peek.id !== null}
    <PeekDrawer
      code={scope}
      id={peek.id}
      {feed}
      onclose={peek.close}
      onopenticket={(id) => peek.show(id)}
      from={peekFrom ?? selected?.id}
      docked
    />
  {/if}
  <UndoToast onundone={restored} />
  {#if viewing !== null}
    {@const { project, ticket } = viewing}
    <AssetViewerHost
      ticketId={ticket}
      code={project}
      assets={assetQueries[ticketKey(viewing)]?.data?.assets ?? []}
      aid={viewing.aid}
      onMove={(aid) => (viewing = { project, ticket, aid })}
      onClose={() => (viewing = null)}
    />
  {/if}
</section>

<style>
  .inbox {
    display: flex;
    flex: 1;
    flex-direction: column;
  }
  .split {
    background: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: 10px;
    display: grid;
    flex: 1;
    grid-template-columns: minmax(18rem, 22rem) minmax(0, 1fr);
    /* clip, not hidden: a hidden overflow would trap the sticky panel. */
    overflow: clip;
  }
  .split.solo {
    flex: none;
    grid-template-columns: minmax(0, 1fr);
  }
  .list {
    background: var(--tk-surface);
    border-right: 1px solid var(--tk-border);
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .solo .list {
    border-right: 0;
  }
  .list-head {
    border-bottom: 1px solid var(--tk-border);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    padding: var(--tk-space-3) var(--tk-space-3) var(--tk-space-2);
  }
  .title {
    font-size: var(--tk-font-size-lg);
    font-weight: 600;
    margin: 0;
  }
  .tabs {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1);
  }
  .tabs button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: 999px;
    color: var(--tk-text);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-xs);
    padding: 1px 10px;
  }
  .tabs button[aria-selected="true"],
  .chips button[aria-pressed="true"] {
    border-color: var(--tk-accent);
    color: var(--tk-accent);
    font-weight: 600;
  }
  .filterchip {
    align-self: flex-start;
    background: none;
    border: 1px dashed color-mix(in srgb, var(--tk-status-doing) 60%, var(--tk-border));
    border-radius: 999px;
    color: var(--tk-status-doing-ink);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-xs);
    padding: 0 8px;
  }
  .filterchip[aria-pressed="true"] {
    background: color-mix(in srgb, var(--tk-status-doing) 14%, transparent);
    border-style: solid;
    font-weight: 600;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .group {
    align-items: baseline;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-xs);
    gap: 6px;
    min-width: 0;
    padding: 10px var(--tk-space-3) 2px;
  }
  .group .t {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .proj {
    flex: none;
    white-space: nowrap;
  }
  .tid {
    color: var(--tk-accent);
    flex: none;
    font-family: var(--tk-font-mono);
    font-size: 0.92em;
    text-decoration: none;
    white-space: nowrap;
  }
  .tid:hover {
    text-decoration: underline;
  }
  .tstatus {
    align-items: center;
    display: inline-flex;
    flex: none;
    gap: 4px;
  }
  .dot {
    border-radius: 50%;
    display: inline-block;
    height: 8px;
    width: 8px;
  }
  .deleted-chip {
    border: 1px solid var(--tk-danger);
    border-radius: 999px;
    color: var(--tk-danger);
    flex: none;
    font-size: var(--tk-font-size-xs);
    padding: 0 var(--tk-space-2);
  }
  .row {
    background: none;
    border: 0;
    border-left: 3px solid transparent;
    color: var(--tk-text);
    cursor: pointer;
    display: block;
    font: inherit;
    padding: 8px var(--tk-space-3) 8px calc(var(--tk-space-3) - 3px);
    text-align: left;
    width: 100%;
  }
  .row:hover {
    background: color-mix(in srgb, var(--tk-accent) 6%, transparent);
  }
  .row[aria-current="true"] {
    background: color-mix(in srgb, var(--tk-accent) 11%, transparent);
    border-left-color: var(--tk-accent);
  }
  .row .q {
    -webkit-box-orient: vertical;
    display: -webkit-box;
    font-weight: 600;
    line-clamp: 2;
    -webkit-line-clamp: 2;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  .row.done .q {
    color: var(--tk-text-muted);
    font-weight: 400;
    text-decoration: line-through;
  }
  .meta {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-2);
    margin-top: 3px;
    min-width: 0;
  }
  .meta > span {
    flex: none;
  }
  .meta > .rec {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .blk {
    color: var(--tk-danger);
    font-weight: 600;
  }
  .warnrow {
    background: color-mix(in srgb, var(--tk-status-doing) 8%, transparent);
  }
  .extra {
    display: grid;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
    padding: 0 var(--tk-space-3) var(--tk-space-2) var(--tk-space-3);
  }
  .extra :global([data-testid="q-outcome"]) {
    margin-top: 0;
  }
  .clar {
    border-left: 3px solid var(--tk-accent);
    min-width: 0;
    padding-left: var(--tk-space-2);
  }
  .closeline {
    align-items: baseline;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-2);
    margin: 0;
  }
  .pill-warn {
    color: var(--tk-status-doing-ink);
    font-weight: 600;
  }
  .linkbtn {
    color: var(--tk-accent);
    font-size: var(--tk-font-size-xs);
    padding: 0;
  }
  .linkbtn:hover:not(:disabled) {
    background: none;
    color: var(--tk-accent);
    text-decoration: underline;
  }
  .confirm {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  .cbtns {
    display: inline-flex;
    gap: var(--tk-space-2);
    margin-left: var(--tk-space-1);
  }
  .list-foot {
    border-top: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-1) var(--tk-space-3);
    margin-top: auto;
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  /* At phone width or on a touch screen there is no keyboard to teach. */
  @media (pointer: coarse), (max-width: 48rem) {
    .keys {
      display: none;
    }
  }
  kbd {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-bottom-width: 2px;
    border-radius: 4px;
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
    margin-right: 2px;
    padding: 0 4px;
  }
  .panel {
    align-self: start;
    max-height: 100vh;
    min-width: 0;
    overflow-y: auto;
    padding: 18px 24px 24px;
    position: sticky;
    top: 0;
  }
  .loop {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    max-width: 40rem;
  }
  .loop code {
    font-family: var(--tk-font-mono);
    overflow-wrap: anywhere;
  }
  .none code {
    font-family: var(--tk-font-mono);
  }
  .none {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .pad {
    padding: var(--tk-space-3);
  }
  .rowerror,
  .error {
    color: var(--tk-danger);
  }
  .unreadable {
    border: 1px solid color-mix(in srgb, var(--tk-danger) 45%, var(--tk-border));
    border-radius: var(--tk-radius);
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 var(--tk-space-2);
    padding: var(--tk-space-1) var(--tk-space-3);
  }
  .unreadable summary {
    cursor: pointer;
  }
  .unreadable p {
    margin: var(--tk-space-1) 0;
    overflow-wrap: anywhere;
  }
  .rowerror {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .skelwrap {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
  }
  .sr {
    height: 1px;
    margin: 0;
    overflow: hidden;
    position: absolute;
    width: 1px;
  }
  /* TCK-srfk: with the ticket drawer docked (see PeekDrawer), the inbox
     yields the drawer's width — minus the shell's own right gutter — and
     folds the triage list away, so the whole question stays readable
     beside it. */
  .inbox.docked {
    margin-right: max(0px, calc(min(44rem, (100vw - var(--shell-side, 0px)) / 2) - (100vw - var(--shell-side, 0px) - 100%) / 2 + var(--tk-space-3)));
  }
  .docked .split {
    grid-template-columns: minmax(0, 1fr);
  }
  .docked .list {
    display: none;
  }
  /* Stacked on a narrow page: the list above the panel. */
  .stacked .split {
    flex: none;
    grid-template-columns: minmax(0, 1fr);
  }
  .stacked .list {
    border-bottom: 1px solid var(--tk-border);
    border-right: 0;
  }
  .stacked .panel {
    max-height: none;
    position: static;
  }
  @media (max-width: 48rem) {
    .split {
      border-radius: var(--tk-radius);
    }
    .inbox .list {
      border-bottom: 0;
    }
  }
</style>
