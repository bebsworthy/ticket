<script lang="ts">
  // Questions inbox route (/:code/q) — the human's answering surface
  // (TCK-0027), rebuilt as a WORKING surface (TCK-0035 Q1); each row still
  // deep-links into its ticket's tab with a focus pulse
  // (`?tab=questions&focus=<qid>`). The nav's open-count badge rides this
  // same route's open-status count; SSE question events keep both live
  // across tabs and CLI subprocesses.
  //
  // TCK-7v8m (context first): every row is a COLLAPSED card (q-9xhjqkz) —
  // the ticket line with its description excerpt, the question (a link to
  // its full page, /:code/q/<qid>), a three-line context excerpt, the
  // blocking / multiple-choice badges, the asker and age, and the option
  // titles with their badges. A card expands in place into the shared
  // QuestionDecision (context, option bodies, Approve per option, the
  // free answer). The Open view is ordered blocking first, then oldest
  // (q-khxrprx) — the question page walks the same order.
  // - Keyboard (lib/inboxKeys.ts): j/k move the focused card, 1–9 PICK an
  //   option (the card expands to show it) and Enter approves the pick
  //   (digits alone never commit); Enter without a pick opens the question
  //   page, o opens the ticket, Esc unwinds.
  // - Each row shows its ticket's status and theme.
  import { tick, untrack } from "svelte";
  import {
    questionAnswer,
    questionApprove,
    questionClarify,
    questionResolve,
    questionUnanswer,
    questionUnapprove,
    questionUnclarify,
    questionsInbox,
  } from "../api/questions.ts";
  import QuestionDecision from "../components/QuestionDecision.svelte";
  import QuestionOutcome from "../components/QuestionOutcome.svelte";
  import type { QuestionActions } from "../lib/questions.ts";
  import { inboxOrder } from "../lib/questionWalk.ts";
  import { themesList } from "../api/registry.ts";
  import { invalidate, useQuery, projectKey } from "../state/queries.svelte.ts";
  import { ConflictError } from "../api/envelope.ts";
  import {
    absoluteStamp,
    ageAgo,
    ageOf,
    contextExcerpt,
    decisionDate,
    detailFocusLink,
    questionPageLink,
  } from "../lib/questions.ts";
  import { inboxKey, type InboxKeyRow } from "../lib/inboxKeys.ts";
  import { help } from "../lib/help.svelte.ts";
  import { palette } from "../lib/palette.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import MarkdownView from "../components/MarkdownView.svelte";
  import { assetUrlMap, mentionsAssets, useTicketAssets } from "../lib/assetUrls.ts";
  import type { QueryEntry } from "../state/queries.svelte.ts";
  import type { AssetRow } from "../api/types.ts";
  import StatusBadge from "../components/StatusBadge.svelte";
  import ThemeChip from "../components/ThemeChip.svelte";
  import type { QuestionInboxData, QuestionInboxRow, ThemeRow } from "../api/types.ts";

  let { code }: { code: string } = $props();

  const projectCode = untrack(() => code);
  const inbox = useQuery<QuestionInboxData>(
    projectKey(projectCode, "/api/questions?status=open&status=answered"),
    () => questionsInbox(["open", "answered"]),
  );
  // The theme chips' colors + names: the SAME cache entry the board and
  // the theme manager mount (no extra fetch when either was visited).
  const themes = useQuery<ThemeRow[]>(projectKey(projectCode, "/api/themes"), themesList);

  $effect(() => {
    inbox.mounted = true;
    themes.mounted = true;
    return () => {
      inbox.mounted = false;
      themes.mounted = false;
    };
  });

  const themeBySlug = $derived(
    new Map((Array.isArray(themes.data) ? themes.data : []).map((row) => [row.slug, row])),
  );

  // Q1 (TCK-0035): opens first-class; answered one click away.
  let view = $state<"open" | "answered">("open");
  /** TCK-7v8m: every card starts collapsed; these are the expanded ones. */
  let expandedIds = $state<Set<string>>(new Set());
  let busy = $state<Record<string, boolean>>({});
  let errors = $state<Record<string, string>>({});

  const rows = $derived(inbox.data?.rows ?? []);

  // TCK-hg07: `assets/<name>` references resolve here too. The inbox has
  // no per-row asset list, so a ticket's list is fetched only when one of
  // its rows' markdown mentions `assets/` (a plain inbox makes no extra
  // request). One query per ticket, shared by its rows.
  let assetQueries = $state<Record<string, QueryEntry<{ assets: AssetRow[] }>>>({});
  $effect(() => {
    const wanted = new Set(
      rows
        .filter((row) =>
          mentionsAssets(row.question, row.context, ...row.suggestions.flatMap((s) => [s.text, s.detail])),
        )
        .map((row) => row.ticket),
    );
    const next: Record<string, QueryEntry<{ assets: AssetRow[] }>> = {};
    for (const ticket of wanted) next[ticket] = untrack(() => useTicketAssets(ticket, projectCode));
    for (const query of Object.values(next)) query.mounted = true;
    assetQueries = next;
    return () => {
      for (const query of Object.values(next)) query.mounted = false;
    };
  });
  const assetMaps = $derived(
    new Map(
      Object.entries(assetQueries).map(([ticket, query]) => [
        ticket,
        assetUrlMap(ticket, projectCode, query.data?.assets),
      ]),
    ),
  );
  // TCK-7v8m: blocking first, then oldest — the question page's walk.
  const visible = $derived(inboxOrder(rows).filter((row) => row.status === view));

  function isExpanded(row: QuestionInboxRow): boolean {
    return expandedIds.has(row.id);
  }

  function setExpanded(row: QuestionInboxRow, open: boolean): void {
    const next = new Set(expandedIds);
    if (open) next.add(row.id);
    else next.delete(row.id);
    expandedIds = next;
  }

  function toggle(row: QuestionInboxRow): void {
    setExpanded(row, !isExpanded(row));
  }

  function approvable(row: QuestionInboxRow): number[] {
    if (row.status !== "open") return [];
    return row.suggestions.flatMap((suggestion, index) => (suggestion.approved ? [] : [index]));
  }

  // --- keyboard focus (TCK-0100) ------------------------------------------------------

  let focusId = $state<string | null>(null);
  /** The picked suggestion (0-based) of the FOCUSED question. */
  let pick = $state<number | null>(null);
  // Plain memory (not state): where the focus sat, so a row that leaves
  // the view (approved → answered) hands the focus to its successor.
  let focusIndex = 0;
  let seeded = false;

  $effect(() => {
    const ids = visible.map((row) => row.id);
    const loaded = inbox.data !== undefined;
    untrack(() => {
      if (!seeded) {
        if (!loaded) return;
        seeded = true;
        focusId = ids[0] ?? null; // the first open question is where work starts
        return;
      }
      if (focusId !== null && !ids.includes(focusId)) {
        focusId = ids.length > 0 ? ids[Math.min(focusIndex, ids.length - 1)]! : null;
        pick = null;
      }
      if (focusId !== null) focusIndex = ids.indexOf(focusId);
    });
  });

  function setView(next: "open" | "answered"): void {
    view = next;
    focusId = rows.find((row) => row.status === next)?.id ?? null;
    focusIndex = 0;
    pick = null;
  }

  function focusRow(id: string, scroll: boolean): void {
    if (focusId !== id) pick = null;
    focusId = id;
    // The effect above reads focusId untracked, so a move by j/k or a
    // click must record its position itself (TCK-0115) — otherwise the
    // handover lands on wherever the focus sat at the last list change.
    focusIndex = Math.max(0, visible.findIndex((row) => row.id === id));
    if (!scroll) return;
    void tick().then(() => {
      const el = document.querySelector(`[data-testid="inbox-row"][data-qid="${CSS.escape(id)}"]`);
      if (el && typeof el.scrollIntoView === "function") el.scrollIntoView({ block: "nearest" });
    });
  }

  function openTicket(row: QuestionInboxRow): void {
    router.go(detailFocusLink(projectCode, row.ticket, row.id));
  }

  function typingInto(event: KeyboardEvent): boolean {
    const el = event.target as Element | null;
    return !!el?.closest("input, textarea, select, [contenteditable]");
  }

  function onInboxKeydown(event: KeyboardEvent): void {
    if (typingInto(event) || event.metaKey || event.ctrlKey || event.altKey) return;
    if (help.open || palette.open) return; // a modal owns the keyboard
    // A focused link/button owns its own Enter (the row link, Approve, …).
    if (event.key === "Enter" && (event.target as Element | null)?.closest?.("a, button")) return;
    const keyRows: InboxKeyRow[] = visible.map((row) => ({ id: row.id, approvable: approvable(row) }));
    const action = inboxKey(event.key, keyRows, { focus: focusId, pick });
    const rowOf = (id: string) => visible.find((row) => row.id === id);
    switch (action.kind) {
      case "none":
        return;
      case "focus":
        focusRow(action.id, true);
        break;
      case "pick": {
        pick = action.index;
        const row = rowOf(action.id);
        if (row && !isExpanded(row)) setExpanded(row, true);
        break;
      }
      case "approve": {
        const row = rowOf(action.id);
        if (row) void approve(row, action.index);
        break;
      }
      case "open": {
        // TCK-7v8m: Enter (no pick) opens the question page; o the ticket.
        const row = rowOf(action.id);
        if (row && event.key === "Enter") router.go(questionPageLink(projectCode, row.id));
        else if (row) openTicket(row);
        break;
      }
      case "unpick":
        pick = null;
        break;
      case "blur":
        focusId = null;
        break;
    }
    event.preventDefault();
  }

  // --- mutations ----------------------------------------------------------------------

  function refresh(): void {
    invalidate("/api/questions");
  }

  function noteError(row: QuestionInboxRow, cause: unknown): void {
    if (cause instanceof ConflictError) {
      // Committed with drift remaining — the refresh is authoritative.
      errors[row.id] = "";
      refresh();
    } else {
      errors[row.id] = (cause as Error).message;
    }
  }

  /** Enter on a keyboard pick: approve suggestion `index` (0-based). The
   * card's own buttons go through {@link rowActions}. */
  async function approve(row: QuestionInboxRow, index: number): Promise<void> {
    if (busy[row.id]) return;
    busy = { ...busy, [row.id]: true };
    errors = { ...errors, [row.id]: "" };
    try {
      await questionApprove(row.ticket, row.id, index + 1);
      if (focusId === row.id) pick = null;
      refresh(); // the row moves to Answered on the refetch
    } catch (cause) {
      noteError(row, cause);
    } finally {
      busy = { ...busy, [row.id]: false };
    }
  }

  /** TCK-6cbv: clear the free answer (the answered card's Clear). */
  async function clearAnswer(row: QuestionInboxRow): Promise<void> {
    if (busy[row.id]) return;
    busy = { ...busy, [row.id]: true };
    errors = { ...errors, [row.id]: "" };
    try {
      await questionUnanswer(row.ticket, row.id);
      refresh();
    } catch (cause) {
      noteError(row, cause);
    } finally {
      busy = { ...busy, [row.id]: false };
    }
  }

  /** One QuestionDecision write: a ConflictError committed (drift left)
   * and counts as landed; any other error rejects to the component, which
   * shows it under the section that sent it. */
  async function write(send: () => Promise<unknown>): Promise<void> {
    try {
      await send();
    } catch (cause) {
      if (!(cause instanceof ConflictError)) throw cause;
    } finally {
      refresh();
    }
  }

  /** TCK-7v8m: the expanded card's decision writes. */
  function rowActions(row: QuestionInboxRow): QuestionActions {
    return {
      approve: async (n) => {
        await write(() => questionApprove(row.ticket, row.id, n));
        if (focusId === row.id) pick = null;
      },
      unapprove: (n) => write(() => questionUnapprove(row.ticket, row.id, n)),
      answer: (text) => write(() => questionAnswer(row.ticket, row.id, text)),
      clarify: (note) => write(() => questionClarify(row.ticket, row.id, note)),
      unclarify: () => write(() => questionUnclarify(row.ticket, row.id)),
    };
  }

  async function resolve(row: QuestionInboxRow): Promise<void> {
    if (busy[row.id]) return;
    if (!confirm(`resolve ${row.id}? agent action — force close (resolved is final)`)) return;
    busy = { ...busy, [row.id]: true };
    try {
      await questionResolve(row.ticket, row.id);
      refresh();
    } catch (cause) {
      noteError(row, cause);
    } finally {
      busy = { ...busy, [row.id]: false };
    }
  }
</script>

<svelte:window onkeydown={onInboxKeydown} />

<section class="inbox" data-testid="questions-inbox">
  <h1 class="tk-page-title">{projectCode} questions</h1>
  <p class="note">
    The agent's decisions land here — approve, answer, and the loop closes itself.
    <span class="keys">
      <kbd>j</kbd>/<kbd>k</kbd> move · <kbd>1</kbd>–<kbd>9</kbd> pick · <kbd>↵</kbd> approve or
      open the question · <kbd>o</kbd> open the ticket
    </span>
  </p>

  <div class="views" role="tablist" aria-label="question state" data-testid="inbox-views">
    <button
      type="button"
      role="tab"
      class:active={view === "open"}
      aria-selected={view === "open"}
      data-testid="inbox-view-open"
      onclick={() => setView("open")}
    >
      Open {rows.filter((row) => row.status === "open").length}
    </button>
    <button
      type="button"
      role="tab"
      class:active={view === "answered"}
      aria-selected={view === "answered"}
      data-testid="inbox-view-answered"
      onclick={() => setView("answered")}
    >
      Answered {rows.filter((row) => row.status === "answered").length}
    </button>
  </div>

  {#if inbox.error && !inbox.data}
    <p class="error" data-testid="inbox-error">{(inbox.error as Error).message}</p>
  {:else if inbox.loading && !inbox.data}
    <div class="skelwrap" data-testid="inbox-loading" role="status">
      <p class="sr">Loading…</p>
      {#each [0, 1, 2] as ghost (ghost)}
        <div class="tk-skel-card">
          <span class="tk-skel-line" style="width:30%"></span>
          <span class="tk-skel-line" style="width:70%"></span>
        </div>
      {/each}
    </div>
  {:else if rows.length === 0}
    <div class="empty" data-testid="inbox-empty">
      <!-- The spec's empty state, VERBATIM — it teaches the loop. -->
      <p>
        No open questions. When your coding agent needs a decision, it runs
        <code>ticket task &lt;ID&gt; question add</code> — questions land here, you approve a
        suggestion or write an answer, and the agent picks it up with
        <code>ticket task &lt;ID&gt; question list --status answered</code>.
      </p>
    </div>
  {:else}
    <ul data-testid="inbox-list">
      {#each visible as row (row.id)}
        {@const isOpen = isExpanded(row)}
        {@const focused = focusId === row.id}
        {@const themeRow = row.ticket_theme ? themeBySlug.get(row.ticket_theme) : undefined}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <li
          data-testid="inbox-row"
          data-qid={row.id}
          data-status={row.status}
          data-focused={focused ? "true" : undefined}
          class:focused
          onclick={() => focusRow(row.id, false)}
        >
            <!-- TCK-0054: the whole row body toggles (the ~14px arrow was
                 the only hit target); the link and the arrow button keep
                 their own semantics — the guard skips them. -->
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <header
              class="line"
              onclick={(event) => {
                if ((event.target as Element).closest("a, button")) return;
                toggle(row);
              }}
            >
              <button
                type="button"
                class="tk-btn tk-btn-secondary tk-btn-sm expand"
                aria-expanded={isOpen}
                aria-label="toggle question"
                onclick={() => toggle(row)}
              >
                {isOpen ? "▾" : "▸"}
              </button>
            <span class="qid mono">{row.id}</span>
            <a
              class="ticket mono"
              data-testid="inbox-row-link"
              href={detailFocusLink(projectCode, row.ticket, row.id)}
              onclick={(event) => {
                if (!isPlainClick(event)) return;
                event.preventDefault();
                openTicket(row);
              }}
            >
              {row.ticket}
            </a>
            <span class="title">{row.ticket_title}</span>
            <!-- TCK-0100: the ticket's own state beside its title. -->
            {#if row.ticket_status}
              <span class="tstatus" data-testid="inbox-ticket-status"><StatusBadge status={row.ticket_status} /></span>
            {/if}
            {#if row.ticket_theme}
              <span class="ttheme" data-testid="inbox-ticket-theme">
                <ThemeChip slug={row.ticket_theme} label={themeRow?.name} color={themeRow?.color ?? null} />
              </span>
            {/if}
            {#if row.ticket_deleted}
              <span class="deleted-chip" data-testid="inbox-deleted-chip">deleted</span>
            {/if}
            {#if row.clarify}
              <!-- TCK-6cbv: handed back to the agent for more context. -->
              <span class="waiting" data-testid="inbox-waiting-marker" title={absoluteStamp(row.clarify.date)}>Waiting on agent</span>
            {/if}
            <span class="status" data-status={row.status}>{row.status}</span>
            <!-- TCK-y72z: an answered row's age counts from its decision. -->
            <span class="age" data-testid="inbox-age" title={absoluteStamp(decisionDate(row) ?? row.date)}>{ageOf(decisionDate(row) ?? row.date)}</span>
          </header>

          <!-- TCK-7v8m: the ticket's own words, two lines at most. -->
          {#if row.ticket_excerpt}
            <p class="texcerpt" data-testid="inbox-ticket-excerpt">{row.ticket_excerpt}</p>
          {/if}
          {#if row.blocking || row.multiple || row.asked_by}
            <p class="badges">
              {#if row.blocking}<span class="badge warn" data-testid="inbox-blocking">blocking</span>{/if}
              {#if row.multiple}<span class="badge" data-testid="inbox-multiple">multiple choice</span>{/if}
              {#if row.asked_by}<span class="asker" data-testid="inbox-asker">asked by {row.asked_by}</span>{/if}
            </p>
          {/if}

          {#if !isOpen}
            {@const excerpt = contextExcerpt(row.context)}
            <a
              class="qlink"
              href={questionPageLink(projectCode, row.id)}
              data-testid="inbox-question-link"
              onclick={(event) => {
                if (!isPlainClick(event)) return;
                event.preventDefault();
                router.go(questionPageLink(projectCode, row.id));
              }}
            >
              <MarkdownView source={row.question} inline assetUrls={assetMaps.get(row.ticket)} />
            </a>
            {#if row.status === "answered"}
              <!-- TCK-y72z: the outcome without expanding. -->
              <QuestionOutcome view={row} assetUrls={assetMaps.get(row.ticket)} />
            {/if}
            {#if excerpt}
              <div class="cexcerpt" data-testid="inbox-context-excerpt">
                <MarkdownView source={excerpt} inline assetUrls={assetMaps.get(row.ticket)} />
              </div>
            {/if}
            {#if row.suggestions.length > 0}
              <ol class="opts" aria-label="options">
                {#each row.suggestions as suggestion, index (index)}
                  <li class:approved={suggestion.approved} data-testid="inbox-option" data-idx={index}>
                    <span class="mark" aria-hidden="true">{suggestion.approved ? "✓" : index + 1}</span>
                    <MarkdownView source={suggestion.text} inline assetUrls={assetMaps.get(row.ticket)} />
                    {#if suggestion.recommended}<span class="badge rec">recommended</span>{/if}
                    {#if row.default === index + 1}<span class="badge">default if unanswered</span>{/if}
                  </li>
                {/each}
              </ol>
            {/if}
          {:else}
            <div class="body">
              <QuestionDecision
                view={row}
                assetUrls={assetMaps.get(row.ticket)}
                actions={row.ticket_deleted ? undefined : rowActions(row)}
                pick={focused ? pick : null}
                headingLevel={3}
                disabled={busy[row.id] === true}
                compact
              />
              {#if row.status === "answered"}
                {#if row.answer}
                  <blockquote class="answer">
                    <strong>Answer</strong> ({ageAgo(decisionDate(row) ?? row.answer.date)}): {row.answer.text}
                    <!-- TCK-6cbv: clear the free answer. -->
                    <button
                      type="button"
                      class="tk-btn tk-btn-ghost tk-btn-sm"
                      data-testid="inbox-answer-clear"
                      disabled={busy[row.id] === true}
                      onclick={() => void clearAnswer(row)}
                    >
                      Clear
                    </button>
                  </blockquote>
                {/if}
                <div class="resolve">
                  <button type="button" class="tk-btn tk-btn-secondary" disabled={busy[row.id] === true} onclick={() => void resolve(row)}>
                    Resolve
                  </button>
                  <span class="agent-action">agent action — force close</span>
                </div>
              {/if}
            </div>
          {/if}
          <p class="links">
            <a
              class="context"
              href={questionPageLink(projectCode, row.id)}
              data-testid="inbox-open-page"
              onclick={(event) => {
                if (!isPlainClick(event)) return;
                event.preventDefault();
                router.go(questionPageLink(projectCode, row.id));
              }}>Full page ↗</a
            >
            <a class="context" href={detailFocusLink(projectCode, row.ticket, row.id)}>Open in {row.ticket} ↗</a>
          </p>

          {#if errors[row.id]}
            <p class="error rowerror" data-testid="inbox-row-error">{errors[row.id]}</p>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  /* TCK-0101: type from .tk-page-title (tokens.css). */
  h1 {
    margin: 0 0 var(--tk-space-2);
  }
  .note {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 var(--tk-space-3);
  }
  .keys {
    margin-left: var(--tk-space-2);
    white-space: nowrap;
  }
  /* At phone width there is no keyboard to teach. */
  @media (pointer: coarse) {
    .keys {
      display: none;
    }
  }
  kbd {
    border: 1px solid var(--tk-border);
    border-radius: 4px;
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
    padding: 0 3px;
  }
  .tstatus,
  .ttheme {
    display: inline-flex;
    flex: none;
  }
  .views {
    display: flex;
    gap: var(--tk-space-2);
    margin-bottom: var(--tk-space-3);
  }
  .views button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px var(--tk-space-3);
  }
  .views button.active {
    background: var(--tk-surface);
    border-color: var(--tk-accent);
    color: var(--tk-text);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  /* The inbox rows (the suggestion list nests its own ul/li — scoped to
     the direct children so its rows stay plain lines). */
  ul[data-testid="inbox-list"] > li {
    background: color-mix(in srgb, var(--tk-surface) 65%, transparent);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  /* TCK-0100: the keyboard focus (j/k) — an accent edge, not a box. */
  ul[data-testid="inbox-list"] > li.focused {
    border-color: color-mix(in srgb, var(--tk-accent) 60%, var(--tk-border));
    box-shadow: inset 3px 0 0 var(--tk-accent);
  }
  .line {
    align-items: center;
    cursor: pointer; /* the row body toggles (TCK-0054); the arrow button stays the keyboard path */
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
  }
  /* TCK-0078 (F10): at phone width the nowrap title elides to a word —
     let it wrap onto its own full-width line below the id/link/status. */
  @media (max-width: 48rem) {
    .line {
      flex-wrap: wrap;
    }
    .line .title {
      flex-basis: 100%;
      order: 9;
      white-space: normal;
    }
  }
  /* TCK-0101: the expand arrow is a small secondary button — the bordered
     look it always had (a leaked `li button[type]` pill, now explicit). */
  .expand {
    color: var(--tk-text-muted);
    padding: 0 var(--tk-space-1);
  }
  .qid {
    color: var(--tk-text);
  }
  .ticket {
    color: var(--tk-accent);
    text-decoration: none;
  }
  .ticket:hover {
    text-decoration: underline;
  }
  .title {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .status[data-status="open"] {
    color: var(--tk-status-doing-ink);
  }
  .status[data-status="answered"] {
    color: var(--tk-status-done);
  }
  .waiting {
    border: 1px solid var(--tk-status-doing);
    border-radius: 999px;
    color: var(--tk-status-doing-ink);
    font-size: var(--tk-font-size-xs, 11px);
    padding: 0 var(--tk-space-2);
  }
  .deleted-chip {
    border: 1px solid var(--tk-danger);
    border-radius: 999px;
    color: var(--tk-danger);
    font-size: var(--tk-font-size-xs, 11px);
    padding: 0 var(--tk-space-2);
  }
  .age {
    color: var(--tk-text-muted);
  }
  .rowerror {
    font-size: var(--tk-font-size-sm);
    margin: 0 0 0 var(--tk-space-4);
    overflow-wrap: anywhere;
  }
  /* TCK-7v8m: the collapsed card. */
  .texcerpt,
  .cexcerpt {
    -webkit-box-orient: vertical;
    color: var(--tk-text-muted);
    display: -webkit-box;
    font-size: var(--tk-font-size-sm);
    line-clamp: 2;
    -webkit-line-clamp: 2;
    margin: 0 0 0 var(--tk-space-4);
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  .cexcerpt {
    color: var(--tk-text);
    line-clamp: 3;
    -webkit-line-clamp: 3;
  }
  .badges {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-2);
    margin: 0 0 0 var(--tk-space-4);
  }
  .badge {
    background: color-mix(in srgb, var(--tk-text) 8%, transparent);
    border-radius: 6px;
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    padding: 0 var(--tk-space-2);
    white-space: nowrap;
  }
  .badge.warn {
    color: var(--tk-status-doing-ink);
  }
  .badge.rec {
    background: color-mix(in srgb, var(--tk-accent) 16%, transparent);
    color: var(--tk-accent);
  }
  .asker {
    color: var(--tk-text-muted);
  }
  .qlink {
    color: var(--tk-text);
    font-weight: 600;
    margin-left: var(--tk-space-4);
    overflow-wrap: anywhere;
    text-decoration: none;
  }
  .qlink:hover {
    color: var(--tk-accent);
    text-decoration: underline;
  }
  .opts {
    display: flex;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    gap: 2px;
    list-style: none;
    margin: 0 0 0 var(--tk-space-4);
    padding: 0;
  }
  .opts li {
    align-items: baseline;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
  }
  .opts .mark {
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
    text-align: center;
    width: 1.25em;
  }
  .opts li.approved .mark {
    color: var(--tk-status-done);
    font-weight: 600;
  }
  .body {
    margin-left: var(--tk-space-4);
    min-width: 0;
  }
  .resolve {
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
    margin-top: var(--tk-space-2);
  }
  .answer {
    border-left: 3px solid var(--tk-accent);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-2) 0 0;
    padding-left: var(--tk-space-2);
    white-space: pre-wrap;
  }
  .links {
    display: flex;
    gap: var(--tk-space-3);
    margin: 0 0 0 var(--tk-space-4);
  }
  .agent-action {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    font-style: italic;
  }
  .context {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs, 11px);
    text-decoration: none;
  }
  .context:hover {
    color: var(--tk-accent);
    text-decoration: underline;
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .empty {
    border: 1px dashed var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-4);
  }
  .empty p {
    margin: 0;
  }
  .empty code {
    font-family: var(--tk-font-mono);
    overflow-wrap: anywhere;
  }
  .rowerror,
  .error {
    color: var(--tk-danger);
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
</style>
