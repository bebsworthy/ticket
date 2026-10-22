<script lang="ts">
  // Questions inbox route (/:code/q) — the human's answering surface
  // (TCK-0027), rebuilt as a WORKING surface (TCK-0035 Q1): rows expand
  // in place with approve / answer / resolve so the loop closes without
  // leaving the inbox; each row still deep-links into its ticket's tab
  // with a focus pulse (`?tab=questions&focus=<qid>`) for full context.
  // The nav's "Q N" badge rides this same route's open-status count; SSE
  // question events keep both live across tabs and CLI subprocesses.
  import { untrack } from "svelte";
  import { questionAnswer, questionApprove, questionResolve, questionsInbox } from "../api/questions.ts";
  import { invalidate, useQuery, projectKey } from "../state/queries.svelte.ts";
  import { ConflictError } from "../api/envelope.ts";
  import { ageAgo, ageOf, detailFocusLink } from "../lib/questions.ts";
  import type { QuestionInboxData, QuestionInboxRow } from "../api/types.ts";

  let { code }: { code: string } = $props();

  const projectCode = untrack(() => code);
  const inbox = useQuery<QuestionInboxData>(
    projectKey(projectCode, "/api/questions?status=open&status=answered"),
    () => questionsInbox(["open", "answered"]),
  );

  $effect(() => {
    inbox.mounted = true;
    return () => {
      inbox.mounted = false;
    };
  });

  // Q1 (TCK-0035): opens first-class; answered one click away.
  // TCK-0042: approving is select..submit — a bare click on a suggestion
  // selects it; ONE Approve button (disabled until a selection) commits.
  let view = $state<"open" | "answered">("open");
  let expandedIds = $state<Set<string>>(new Set());
  let drafts = $state<Record<string, string>>({});
  let busy = $state<Record<string, boolean>>({});
  let errors = $state<Record<string, string>>({});
  let selections = $state<Record<string, number>>({});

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

  async function approve(row: QuestionInboxRow, index: number): Promise<void> {
    if (busy[row.id]) return;
    busy = { ...busy, [row.id]: true };
    errors = { ...errors, [row.id]: "" };
    try {
      await questionApprove(row.ticket, row.id, index + 1);
      delete selections[row.id]; // the ✓ state supersedes the selection
      expandedIds = new Set(expandedIds).add(row.id); // ✓ stays visible
      refresh();
    } catch (cause) {
      noteError(row, cause);
    } finally {
      busy = { ...busy, [row.id]: false };
    }
  }

  /** The select-then-submit commit (TCK-0042). */
  function approveSelection(row: QuestionInboxRow): void {
    const index = selections[row.id];
    if (index === undefined) return;
    void approve(row, index);
  }

  /** Radio semantics for the suggestion list: arrows move the selection
   * (and the focus, like native radios) among the still-open rows. */
  function suggestionKeys(row: QuestionInboxRow, event: KeyboardEvent): void {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const options = row.suggestions
      .map((suggestion, index) => (suggestion.approved || row.status !== "open" ? -1 : index))
      .filter((index) => index >= 0);
    if (options.length === 0) return;
    event.preventDefault();
    const current = options.indexOf(selections[row.id] ?? -1);
    let next: number;
    if (current === -1) {
      next = event.key === "ArrowDown" ? options[0]! : options[options.length - 1]!;
    } else {
      const delta = event.key === "ArrowDown" ? 1 : -1;
      next = options[(current + delta + options.length) % options.length]!;
    }
    selections = { ...selections, [row.id]: next };
    const group = event.currentTarget as HTMLElement;
    group.querySelector<HTMLButtonElement>(`[data-idx="${next}"]`)?.focus({ preventScroll: true });
  }

  async function answer(row: QuestionInboxRow): Promise<void> {
    if (busy[row.id]) return;
    const text = drafts[row.id] ?? "";
    if (text.trim().length === 0) {
      errors = { ...errors, [row.id]: "empty answer text — write the answer first" };
      return;
    }
    busy = { ...busy, [row.id]: true };
    errors = { ...errors, [row.id]: "" };
    try {
      await questionAnswer(row.ticket, row.id, text);
      delete drafts[row.id];
      refresh(); // the row flips to answered under its own view toggle
    } catch (cause) {
      noteError(row, cause);
    } finally {
      busy = { ...busy, [row.id]: false };
    }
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

  function toggle(id: string): void {
    const next = new Set(expandedIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    expandedIds = next;
  }
</script>

<section class="inbox" data-testid="questions-inbox">
  <h1>{projectCode} questions</h1>
  <p class="note">the agent's decisions land here — approve, answer, and the loop closes itself</p>

  <div class="views" role="tablist" aria-label="question state" data-testid="inbox-views">
    <button
      type="button"
      role="tab"
      class:active={view === "open"}
      aria-selected={view === "open"}
      data-testid="inbox-view-open"
      onclick={() => (view = "open")}
    >
      open {(inbox.data?.rows ?? []).filter((row) => row.status === "open").length}
    </button>
    <button
      type="button"
      role="tab"
      class:active={view === "answered"}
      aria-selected={view === "answered"}
      data-testid="inbox-view-answered"
      onclick={() => (view = "answered")}
    >
      answered {(inbox.data?.rows ?? []).filter((row) => row.status === "answered").length}
    </button>
  </div>

  {#if inbox.error && !inbox.data}
    <p class="error" data-testid="inbox-error">{(inbox.error as Error).message}</p>
  {:else if inbox.loading && !inbox.data}
    <div class="skelwrap" data-testid="inbox-loading" role="status">
      <p class="sr">loading…</p>
      {#each [0, 1, 2] as ghost (ghost)}
        <div class="tk-skel-card">
          <span class="tk-skel-line" style="width:30%"></span>
          <span class="tk-skel-line" style="width:70%"></span>
        </div>
      {/each}
    </div>
  {:else if (inbox.data?.rows ?? []).length === 0}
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
      {#each (inbox.data?.rows ?? []).filter((row) => row.status === view) as row (row.id)}
        {@const isOpen = expandedIds.has(row.id)}
        <li data-testid="inbox-row" data-qid={row.id} data-status={row.status}>
            <!-- TCK-0054: the whole row body toggles (the ~14px arrow was
                 the only hit target); the link and the arrow button keep
                 their own semantics — the guard skips them. -->
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <header
              class="line"
              onclick={(event) => {
                if ((event.target as Element).closest("a, button")) return;
                toggle(row.id);
              }}
            >
              <button
                type="button"
                class="expand"
                aria-expanded={isOpen}
                aria-label="toggle question"
                onclick={() => toggle(row.id)}
              >
                {isOpen ? "▾" : "▸"}
              </button>
            <span class="qid mono">{row.id}</span>
            <a
              class="ticket mono"
              data-testid="inbox-row-link"
              href={detailFocusLink(projectCode, row.ticket, row.id)}
            >
              {row.ticket}
            </a>
            <span class="title">{row.ticket_title}</span>
            {#if row.ticket_deleted}
              <span class="deleted-chip" data-testid="inbox-deleted-chip">deleted</span>
            {/if}
            <span class="status" data-status={row.status}>{row.status}</span>
            <span class="age" title={row.date}>{ageOf(row.date)}</span>
          </header>

          {#if !isOpen}
            <p class="excerpt" data-testid="inbox-excerpt">{row.question}</p>
          {:else}
            <p class="qtext">{row.question}</p>
            <!-- TCK-0042: select..submit — rows are radios, ONE Approve
                 button (disabled until a selection) commits. -->
            <div
              class="suggest"
              role="radiogroup"
              tabindex="-1"
              aria-label="suggestions"
              onkeydown={(event) => suggestionKeys(row, event)}
            >
              {#each row.suggestions as suggestion, index (index)}
                <div class="suggestion" class:approved={suggestion.approved}>
                  {#if suggestion.approved}
                    <span class="mark">{suggestion.approved ? "✓" : "○"}</span>
                    <span class="stext">{suggestion.text}</span>
                    <span class="tag">approved</span>
                  {:else if row.status === "open"}
                    <button
                      type="button"
                      role="radio"
                      aria-checked={selections[row.id] === index}
                      class="pick"
                      class:sel={selections[row.id] === index}
                      data-testid="inbox-suggestion"
                      data-idx={index}
                      disabled={busy[row.id] === true}
                      onclick={() => (selections = { ...selections, [row.id]: index })}
                    >
                      <span class="mark" aria-hidden="true">{selections[row.id] === index ? "◉" : "○"}</span>
                      <span class="stext">{suggestion.text}</span>
                    </button>
                  {/if}
                </div>
              {/each}
            </div>
            {#if row.status === "open" && row.suggestions.some((suggestion) => !suggestion.approved)}
              <div class="pickbar">
                <button
                  type="button"
                  data-testid="inbox-approve"
                  disabled={busy[row.id] === true || selections[row.id] === undefined}
                  onclick={() => approveSelection(row)}
                >
                  Approve
                </button>
              </div>
            {/if}

            {#if row.status === "open"}
              <div class="composer">
                <textarea
                  rows="2"
                  placeholder="or answer directly…"
                  value={drafts[row.id] ?? ""}
                  oninput={(event) => (drafts = { ...drafts, [row.id]: event.currentTarget.value })}
                ></textarea>
                <button type="button" disabled={busy[row.id] === true} onclick={() => void answer(row)}>
                  Answer
                </button>
              </div>
            {:else if row.answer}
              <blockquote class="answer">
                <strong>Answer</strong> ({ageAgo(row.answer.date)}): {row.answer.text}
              </blockquote>
              <div class="resolve">
                <button type="button" disabled={busy[row.id] === true} onclick={() => void resolve(row)}>
                  Resolve
                </button>
                <span class="agent-action">agent action — force close</span>
              </div>
            {/if}

            <a class="context" href={detailFocusLink(projectCode, row.ticket, row.id)}>
              open in {row.ticket} ↗
            </a>
          {/if}

          {#if errors[row.id]}
            <p class="error rowerror">{errors[row.id]}</p>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  h1 {
    font-size: var(--tk-font-size-lg);
    margin: 0 0 var(--tk-space-2);
  }
  .note {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 var(--tk-space-3);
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
  li {
    background: color-mix(in srgb, var(--tk-surface) 65%, transparent);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  .line {
    align-items: baseline;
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
  .expand {
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    padding: 0 var(--tk-space-1) 0 0;
  }
  .expand:hover {
    color: var(--tk-text);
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
    color: var(--tk-status-doing);
  }
  .status[data-status="answered"] {
    color: var(--tk-status-done);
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
  .excerpt,
  .qtext,
  .rowerror {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 0 calc(var(--tk-space-4));
    overflow-wrap: anywhere;
  }
  .qtext {
    color: var(--tk-text);
  }
  .suggest {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    margin-left: var(--tk-space-4);
  }
  .suggestion {
    align-items: center;
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
  }
  .suggestion .mark {
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
  }
  .suggestion.approved .mark {
    color: var(--tk-status-done);
    font-weight: 600;
  }
  .suggestion .stext {
    flex: 1;
  }
  .suggestion.approved .stext {
    background: color-mix(in srgb, var(--tk-status-done) 14%, transparent);
    border-radius: var(--tk-radius);
    padding: 0 var(--tk-space-1);
  }
  .tag {
    color: var(--tk-status-done);
    font-size: var(--tk-font-size-sm);
  }
  .composer,
  .resolve {
    display: flex;
    gap: var(--tk-space-2);
    margin-left: var(--tk-space-4);
  }
  .composer textarea {
    background: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    flex: 1;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
    resize: vertical;
  }
  li button[type],
  .suggestion button,
  .pickbar button,
  .composer button,
  .resolve button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px var(--tk-space-2);
  }
  .suggestion button:hover:not(:disabled),
  .pickbar button:hover:not(:disabled),
  .composer button:hover:not(:disabled),
  .resolve button:hover:not(:disabled) {
    border-color: var(--tk-accent);
  }
  li button:disabled {
    cursor: default;
    opacity: 0.55;
  }
  /* TCK-0042: the selectable row beats the generic pill (0-2-0 vs 0-1-2)
     — it IS the list row, so it reads as a radio, not a button. */
  .suggestion .pick {
    align-items: center;
    background: none;
    border: none;
    border-radius: var(--tk-radius);
    cursor: pointer;
    display: flex;
    flex: 1;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    padding: 0;
    text-align: left;
  }
  .suggestion .pick:hover:not(:disabled),
  .suggestion .pick.sel {
    background: color-mix(in srgb, var(--tk-accent) 12%, transparent);
  }
  .suggestion .pick:focus-visible {
    outline: 1px solid var(--tk-accent);
  }
  .pickbar {
    display: flex;
    gap: var(--tk-space-2);
    margin-left: var(--tk-space-4);
  }
  .answer {
    border-left: 3px solid var(--tk-accent);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 0 var(--tk-space-4);
    padding-left: var(--tk-space-2);
    white-space: pre-wrap;
  }
  .agent-action {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    font-style: italic;
  }
  .context {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs, 11px);
    margin-left: var(--tk-space-4);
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
  .rowerror {
    font-size: var(--tk-font-size-sm);
  }
</style>
